//! win12files additions 2026-11-19 (user request: "polish it, 100% like Explorer, add features Windows
//! does not have"):
//! - The native Windows "New" menu (CLSID_NewMenu: Folder, Shortcut, Text Document, ...), with icons and rename mode.
//! - Subfolder dropdown from the breadcrumb chevrons (like Explorer).
//! - Preview pane (Alt+P) and Details pane (Alt+Shift+P) via IExplorerPaneVisibility.
//! - Extended "See more" menu (select all/none/invert, copy path, open in Terminal, folder options).
//! - Hidden items and file name extensions from the View menu (the same Explorer settings).
//! - F4 terminal panel (term.rs; not an Explorer feature) with a draggable splitter.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{Interface, GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{E_NOINTERFACE, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, DeleteObject, InvalidateRect, HBITMAP, HGDIOBJ};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IBindCtx, IDataObject, IServiceProvider, IServiceProvider_Impl, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    KEY_SET_VALUE, REG_DWORD,
};
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_HIDDEN, SFGAO_STREAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IContextMenu, IContextMenu2, IContextMenu3, IEnumShellItems, IExplorerBrowser, IExplorerPaneVisibility,
    IExplorerPaneVisibility_Impl, IFolderView2, IShellExtInit, IShellItem, IShellItemArray, IShellItemImageFactory,
    SHCreateItemFromIDList, SHGetIDListFromObject, SHGetPathFromIDListW, ShellExecuteW, BHID_EnumItems,
    CLSID_NewMenu, CMF_NORMAL, CMINVOKECOMMANDINFO, EPS_DEFAULT_OFF, EPS_DEFAULT_ON, EPS_DONTCARE, EPS_FORCE,
    EP_DetailsPane, EP_PreviewPane, SBSP_ABSOLUTE, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
    SVGIO_ALLVIEW, SVSI_DESELECT, SVSI_SELECT, SHELLSTATEA, SHGetSetSettings, SSF_AUTOCHECKSELECT, SSF_MASK,
    SSF_SHOWALLOBJECTS, SSF_SHOWEXTENSIONS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetSubMenu, MoveWindow, SendMessageTimeoutW,
    SetMenuItemInfoW, ShowWindow, TrackPopupMenu, HMENU, HWND_BROADCAST, MENUITEMINFOW, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MIIM_BITMAP, SMTO_ABORTIFHUNG, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_TOPALIGN, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR, WM_SETTINGCHANGE,
};

use crate::files::app::{fm_active, fm_browse, fm_current_view, fm_focus_view, fm_layout, fm_status, free_pidl};
use crate::files::state::{FmWin, FM_TERMH_DIP};
use crate::files::{chrome, term};
use crate::wide::{pcw, to_wide_z};

// ---- forwarding menu messages to IContextMenu2/3 (icons and "New" submenu contents) ----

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

fn screen_pt(h: HWND, x: i32, y: i32) -> POINT {
    let mut pt = POINT { x, y };
    let _ = unsafe { ClientToScreen(h, &mut pt) };
    pt
}

// ---- "New" menu ----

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
        crate::files::bar::fm_run_verb(w, true, &crate::wide::to_wide("NewFolder"));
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
        ACTIVE_MENU.with(|c| *c.borrow_mut() = Some(cm.clone()));
        let pt = screen_pt(w.h, anchor.left, anchor.bottom);
        let id = unsafe {
            TrackPopupMenu(target, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, w.h, None)
        }
        .0;
        ACTIVE_MENU.with(|c| *c.borrow_mut() = None);
        if id > 0 {
            done = invoke(&cm, (id - 1) as u32, w.h);
            if !done {
                fm_status(w, "The new item could not be created", true);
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
        crate::files::bar::fm_run_verb(w, true, &crate::wide::to_wide("NewFolder"));
    }
}

// ---- dropdown chevron breadcrumb ----

/// PIDL of breadcrumb segment `k` (-1 = Desktop root). The caller frees it with free_pidl.
fn crumb_pidl(w: &mut FmWin, k: i32) -> *mut ITEMIDLIST {
    let n = w.crumbs.len() as i32;
    let Some(t) = fm_active(w) else { return std::ptr::null_mut() };
    if t.cur.is_null() {
        return std::ptr::null_mut();
    }
    let p = unsafe { windows::Win32::UI::Shell::ILClone(t.cur) };
    if p.is_null() {
        return p;
    }
    for _ in 0..(n - 1 - k).max(0) {
        if !unsafe { windows::Win32::UI::Shell::ILRemoveLastID(Some(p)) }.as_bool() {
            break;
        }
    }
    p
}

fn item_name(it: &IShellItem) -> Vec<u16> {
    match unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) } {
        Ok(s) => {
            let v = unsafe { s.as_wide() }.to_vec();
            unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
            v
        }
        Err(_) => Vec::new(),
    }
}

fn item_icon(it: &IShellItem, px: i32) -> HBITMAP {
    match it.cast::<IShellItemImageFactory>() {
        Ok(f) => unsafe { f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY) }.unwrap_or_default(),
        Err(_) => HBITMAP::default(),
    }
}

/// Click on the chevron after segment `k`: list that segment's subfolders (max. 64), pick one to open.
pub(crate) fn chevron_menu(w: &mut FmWin, k: i32, anchor: RECT) {
    let parent = crumb_pidl(w, k);
    if parent.is_null() {
        return;
    }
    let item: Option<IShellItem> = unsafe { SHCreateItemFromIDList(parent) }.ok();
    free_pidl(parent);
    let Some(item) = item else { return };
    let Ok(en) = (unsafe { item.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems) }) else {
        return;
    };
    let mut kids: Vec<(Vec<u16>, IShellItem)> = Vec::new();
    loop {
        let mut one = [None];
        let mut got = 0u32;
        if unsafe { en.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
            break;
        }
        let Some(c) = one[0].take() else { break };
        let mask = SFGAO_FOLDER | SFGAO_HIDDEN | SFGAO_STREAM;
        let a = unsafe { c.GetAttributes(mask) }.unwrap_or_default();
        // Folders only; zip files (folder + stream) and hidden items are skipped, like the Explorer dropdown.
        if a.0 & SFGAO_FOLDER.0 == 0 || a.0 & SFGAO_STREAM.0 != 0 || a.0 & SFGAO_HIDDEN.0 != 0 {
            continue;
        }
        kids.push((item_name(&c), c));
        if kids.len() >= 64 {
            break;
        }
    }
    if kids.is_empty() {
        return;
    }
    // Normal folders are sorted like Explorer (case-insensitive); the Desktop root keeps the shell order.
    if k >= 0 {
        kids.sort_by_key(|(n, _)| String::from_utf16_lossy(n).to_lowercase());
    }
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(w.h) } as i32;
    let icon_px = 16 * dpi.max(96) / 96;
    let mut bmps: Vec<HBITMAP> = Vec::new();
    for (i, (name, it)) in kids.iter().enumerate() {
        let mut s = name.clone();
        s.push(0);
        let _ = unsafe { AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(s.as_ptr())) };
        let bmp = item_icon(it, icon_px);
        if !bmp.is_invalid() {
            let mii = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP,
                hbmpItem: bmp,
                ..Default::default()
            };
            let _ = unsafe { SetMenuItemInfoW(menu, (i + 1) as u32, false, &mii) };
            bmps.push(bmp);
        }
    }
    let pt = screen_pt(w.h, anchor.left, anchor.bottom);
    let id = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, w.h, None) }.0;
    let _ = unsafe { DestroyMenu(menu) };
    for b in bmps {
        let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
    }
    if id > 0 {
        if let Some((_, it)) = kids.get((id - 1) as usize) {
            if let Ok(p) = unsafe { SHGetIDListFromObject(it) } {
                if let Some(t) = fm_active(w) {
                    let _ = fm_browse(t, p);
                }
                free_pidl(p);
            }
        }
    }
}

// ---- panel Pratinjau / Detail ----

static PANE_PREVIEW: AtomicBool = AtomicBool::new(false);
static PANE_DETAILS: AtomicBool = AtomicBool::new(false);

#[windows::core::implement(IExplorerPaneVisibility)]
struct FmPanes {
    site: crate::files::filter::FilterText,
}

impl IExplorerPaneVisibility_Impl for FmPanes_Impl {
    fn GetPaneState(&self, ep: *const GUID) -> windows::core::Result<u32> {
        let ep = unsafe { ep.as_ref() }.copied().unwrap_or_default();
        // Log once per GUID: confirms which panes DefView actually asks about (2026-11-19, duplicate status).
        {
            static SEEN: std::sync::Mutex<Vec<u128>> = std::sync::Mutex::new(Vec::new());
            if let Ok(mut s) = SEEN.lock() {
                if !s.contains(&ep.to_u128()) && s.len() < 32 {
                    s.push(ep.to_u128());
                    crate::log::log(&format!("files: pane queried {{{:?}}}", ep));
                }
            }
        }
        let on = if ep == windows::Win32::UI::Shell::EP_NavPane {
            // Second pane of the split view: only one navigation tree (in the left pane), like Dolphin.
            // Forced (not DONTCARE) so the tree comes back after the split view closes.
            Some(!self.site.no_nav.load(Ordering::Relaxed))
        } else if ep == EP_PreviewPane {
            Some(PANE_PREVIEW.load(Ordering::Relaxed))
        } else if ep == EP_DetailsPane {
            Some(PANE_DETAILS.load(Ordering::Relaxed))
        } else if ep == EP_STATUS_BAR || ep == EP_COMMANDS || ep == EP_COMMANDS_ORGANIZE || ep == EP_COMMANDS_VIEW {
            // Our status bar already shows "N items, M selected"; the built-in bar would duplicate it.
            // The old command bar (Organise / Include in library / New folder) duplicates our own toolbar.
            Some(false)
        } else {
            None
        };
        Ok(match on {
            Some(true) => (EPS_DEFAULT_ON.0 | EPS_FORCE.0) as u32,
            Some(false) => (EPS_DEFAULT_OFF.0 | EPS_FORCE.0) as u32,
            None => EPS_DONTCARE.0 as u32,
        })
    }
}

/// EP_StatusBar (shlguid.h).
const EP_STATUS_BAR: GUID = GUID::from_u128(0x65bcde4f_4f07_4f27_83a7_1afca4df7ddd);
/// EP_Commands, EP_Commands_Organize, EP_Commands_View (shlguid.h): Windows 7 style command bar.
const EP_COMMANDS: GUID = GUID::from_u128(0xd9745868_ca5f_4a76_91cd_f5a129fbb076);
const EP_COMMANDS_ORGANIZE: GUID = GUID::from_u128(0x72e81700_e3ec_4660_bf24_3c3b7b648806);
const EP_COMMANDS_VIEW: GUID = GUID::from_u128(0x21f7c32d_eeaa_439b_bb51_37b96fd6a943);

/// SID_ExplorerPaneVisibility (shlguid.h); not in the windows crate.
const SID_EXPLORER_PANE_VISIBILITY: GUID = GUID::from_u128(0xe07010ec_bc17_44c0_97b0_46c7c95b9edc);

#[windows::core::implement(IServiceProvider)]
struct FmSite {
    vis: IExplorerPaneVisibility,
    filter: crate::files::filter::FilterText,
}

impl IServiceProvider_Impl for FmSite_Impl {
    fn QueryService(&self, sid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> windows::core::Result<()> {
        if ppv.is_null() {
            return Err(E_NOINTERFACE.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if unsafe { sid.as_ref() } == Some(&SID_EXPLORER_PANE_VISIBILITY) {
            return unsafe { self.vis.query(riid, ppv) }.ok();
        }
        Err(E_NOINTERFACE.into())
    }
}

/// Attach the pane site to the IExplorerBrowser (before Initialize).
pub(crate) fn panes_attach(eb: &IExplorerBrowser, filter: crate::files::filter::FilterText) {
    let vis: IExplorerPaneVisibility = FmPanes { site: filter.clone() }.into();
    let site: IServiceProvider = FmSite { vis, filter }.into();
    if let Ok(ows) = eb.cast::<IObjectWithSite>() {
        let _ = unsafe { ows.SetSite(&site) };
    }
}

/// Detach the site (before Destroy) so the site object is released too.
pub(crate) fn panes_detach(eb: &IExplorerBrowser) {
    if let Ok(ows) = eb.cast::<IObjectWithSite>() {
        let _ = unsafe { ows.SetSite(None::<&windows::core::IUnknown>) };
    }
}

pub(crate) fn pane_on(details: bool) -> bool {
    if details {
        PANE_DETAILS.load(Ordering::Relaxed)
    } else {
        PANE_PREVIEW.load(Ordering::Relaxed)
    }
}

/// Alt+P / Alt+Shift+P: the preview and details panes replace each other, like Explorer.
pub(crate) fn pane_toggle(w: &mut FmWin, details: bool) {
    let (me, other) = if details { (&PANE_DETAILS, &PANE_PREVIEW) } else { (&PANE_PREVIEW, &PANE_DETAILS) };
    let on = !me.load(Ordering::Relaxed);
    me.store(on, Ordering::Relaxed);
    if on {
        other.store(false, Ordering::Relaxed);
    }
    pane_settings_save();
    // ExplorerBrowser reads the pane state during navigation: reload the active folder without adding history.
    if let Some(t) = fm_active(w) {
        if let (Some(eb), false) = (t.eb.clone(), t.cur.is_null()) {
            t.hist_from = t.hist.cur;
            t.hist_pending = true;
            if unsafe { eb.BrowseToIDList(t.cur, SBSP_ABSOLUTE) }.is_err() {
                t.hist_pending = false;
            }
        }
    }
}

const PANE_KEY: &str = "Software\\Win12Shell\\Files";

/// Load the saved pane state (HKCU\Software\Win12Shell\Files: Preview, Details).
pub(crate) fn pane_settings_load() {
    PANE_PREVIEW.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Preview").unwrap_or(0) == 1, Ordering::Relaxed);
    PANE_DETAILS.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Details").unwrap_or(0) == 1, Ordering::Relaxed);
}

fn pane_settings_save() {
    let key = to_wide_z(PANE_KEY);
    let mut hk = HKEY::default();
    let r = unsafe {
        windows::Win32::System::Registry::RegCreateKeyExW(
            HKEY_CURRENT_USER,
            pcw(&key),
            None,
            PCWSTR::null(),
            windows::Win32::System::Registry::REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hk,
            None,
        )
    };
    if r.is_err() {
        return;
    }
    for (name, v) in [("Preview", &PANE_PREVIEW), ("Details", &PANE_DETAILS)] {
        let n = to_wide_z(name);
        let d: u32 = v.load(Ordering::Relaxed) as u32;
        let _ = unsafe { RegSetValueExW(hk, pcw(&n), None, REG_DWORD, Some(&d.to_le_bytes())) };
    }
    let _ = unsafe { RegCloseKey(hk) };
}

fn reg_dword(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let key = to_wide_z(path);
    let n = to_wide_z(name);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(root, pcw(&key), None, KEY_QUERY_VALUE, &mut hk) }.is_err() {
        return None;
    }
    let mut buf = [0u8; 4];
    let mut len = 4u32;
    let r = unsafe { RegQueryValueExW(hk, pcw(&n), None, None, Some(buf.as_mut_ptr()), Some(&mut len)) };
    let _ = unsafe { RegCloseKey(hk) };
    if r.is_err() {
        return None;
    }
    Some(u32::from_le_bytes(buf))
}

// ---- hidden items / file name extensions (the same Explorer settings) ----

const ADV_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";

/// Explorer\Advanced settings: (value name, value when on, value when off, default).
pub(crate) const ADV_HIDDEN: usize = 0;
pub(crate) const ADV_EXT: usize = 1;
pub(crate) const ADV_CHECK: usize = 2;
pub(crate) const ADV_COMPACT: usize = 3;
const ADV: [(&str, u32, u32, u32); 4] =
    [("Hidden", 1, 2, 2), ("HideFileExt", 0, 1, 1), ("AutoCheckSelect", 1, 0, 0), ("UseCompactMode", 1, 0, 0)];

/// SHELLSTATE bits for settings that have an SSF_*: (mask, bitfield 1 or 2, bit). Compact (UseCompactMode) has none.
fn adv_ssf(which: usize) -> Option<(SSF_MASK, bool, i32)> {
    match which {
        ADV_HIDDEN => Some((SSF_SHOWALLOBJECTS, true, 1 << 0)),
        ADV_EXT => Some((SSF_SHOWEXTENSIONS, true, 1 << 1)),
        ADV_CHECK => Some((SSF_AUTOCHECKSELECT, false, 1 << 3)),
        _ => None,
    }
}

pub(crate) fn adv_on(which: usize) -> bool {
    if let Some((mask, first, bit)) = adv_ssf(which) {
        let mut ss = SHELLSTATEA::default();
        unsafe { SHGetSetSettings(Some(&mut ss), mask, false) };
        let v = if first { ss._bitfield1 } else { ss._bitfield2 };
        return v & bit != 0;
    }
    let (name, on, _, def) = ADV[which.min(ADV.len() - 1)];
    reg_dword(HKEY_CURRENT_USER, ADV_KEY, name).unwrap_or(def) == on
}

/// Change Explorer view settings (hidden items, extensions, check boxes, compact) like Explorer's View menu.
/// Those with an SSF_* go through SHGetSetSettings (registry + shell cache + broadcast, same as Explorer).
pub(crate) fn toggle_adv(w: &mut FmWin, which: usize) {
    let which = which.min(ADV.len() - 1);
    if let Some((mask, first, bit)) = adv_ssf(which) {
        let mut ss = SHELLSTATEA::default();
        unsafe { SHGetSetSettings(Some(&mut ss), mask, false) };
        if first {
            ss._bitfield1 ^= bit;
        } else {
            ss._bitfield2 ^= bit;
        }
        unsafe { SHGetSetSettings(Some(&mut ss), mask, true) };
        if let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) {
            let _ = unsafe { sv.Refresh() };
        }
        return;
    }
    let (name, on, off, _) = ADV[which];
    let val = if adv_on(which) { off } else { on };
    let key = to_wide_z(ADV_KEY);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&key), None, KEY_SET_VALUE, &mut hk) }.is_err() {
        fm_status(w, "The setting could not be changed", true);
        return;
    }
    let n = to_wide_z(name);
    let _ = unsafe { RegSetValueExW(hk, pcw(&n), None, REG_DWORD, Some(&val.to_le_bytes())) };
    let _ = unsafe { RegCloseKey(hk) };
    // Explorer broadcasts "ShellState"; folder views (win12files' too) re-read the settings.
    let s = to_wide_z("ShellState");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(s.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    if let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) {
        let _ = unsafe { sv.Refresh() };
    }
}

// ---- "See more" menu ----

fn folder_view(w: &mut FmWin) -> Option<IFolderView2> {
    fm_active(w).and_then(|t| fm_current_view(t)).and_then(|v| v.cast::<IFolderView2>().ok())
}

fn select_all(w: &mut FmWin, mode: u8) {
    let Some(fv) = folder_view(w) else { return };
    let n = unsafe { fv.ItemCount(SVGIO_ALLVIEW) }.unwrap_or(0);
    for i in 0..n {
        let flag = match mode {
            0 => SVSI_SELECT.0,
            1 => SVSI_DESELECT.0,
            _ => {
                // Invert: check the selection state per item (child PIDL relative to IFolderView::Item).
                let sel = match unsafe { fv.Item(i) } {
                    Ok(p) => {
                        let s = unsafe { fv.GetSelectionState(p) }.unwrap_or(0);
                        free_pidl(p);
                        s & SVSI_SELECT.0 as u32 != 0
                    }
                    Err(_) => false,
                };
                if sel {
                    SVSI_DESELECT.0
                } else {
                    SVSI_SELECT.0
                }
            }
        };
        let _ = unsafe { fv.SelectItem(i, flag as u32) };
    }
    crate::files::bar::fm_refresh_selection(w);
}

/// Path of the active folder (file system); empty when it is not a file folder (Home, This PC).
pub(crate) fn cur_path(w: &mut FmWin) -> String {
    let Some(t) = fm_active(w) else { return String::new() };
    if t.cur.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 260];
    if unsafe { SHGetPathFromIDListW(t.cur, &mut buf) }.as_bool() {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&buf[..n])
    } else {
        String::new()
    }
}

/// Put `s` on the clipboard as Unicode text.
pub(crate) fn clip_set(h: HWND, s: &str) -> bool {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    unsafe {
        if OpenClipboard(Some(h)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
            let p = GlobalLock(hg) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                let _ = GlobalUnlock(hg);
                ok = SetClipboardData(13, Some(HANDLE(hg.0))).is_ok();
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Ctrl+Shift+C: copy the paths of the selected items (quoted, one per line) or the active folder, like "Copy as path".
pub(crate) fn copy_path(w: &mut FmWin) {
    let mut out: Vec<String> = Vec::new();
    if let Some(fv) = folder_view(w) {
        if let Ok(arr) = unsafe { fv.GetSelection(false) } {
            let arr: IShellItemArray = arr;
            let n = unsafe { arr.GetCount() }.unwrap_or(0);
            for i in 0..n {
                if let Ok(it) = unsafe { arr.GetItemAt(i) } {
                    if let Ok(s) = unsafe { it.GetDisplayName(SIGDN_FILESYSPATH) } {
                        out.push(format!("\"{}\"", String::from_utf16_lossy(unsafe { s.as_wide() })));
                        unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
                    }
                }
            }
        }
    }
    if out.is_empty() {
        let p = cur_path(w);
        if !p.is_empty() {
            out.push(format!("\"{}\"", p));
        }
    }
    if out.is_empty() {
        fm_status(w, "This location has no file path", true);
        return;
    }
    let n = out.len();
    if clip_set(w.h, &out.join("\r\n")) {
        fm_status(w, &if n == 1 { "Path copied".to_string() } else { format!("{} paths copied", n) }, false);
    }
}

/// "Open in Terminal": Windows Terminal when available, otherwise PowerShell, in the active folder.
pub(crate) fn open_external_terminal(w: &mut FmWin) {
    let dir = cur_path(w);
    let dirw = to_wide_z(&dir);
    let dir_p = if dir.is_empty() { PCWSTR::null() } else { pcw(&dirw) };
    let open = to_wide_z("open");
    let wt = to_wide_z("wt.exe");
    let args = to_wide_z(&if dir.is_empty() { String::new() } else { format!("-d \"{}\"", dir) });
    let r = unsafe { ShellExecuteW(Some(w.h), pcw(&open), pcw(&wt), pcw(&args), dir_p, SW_SHOWNORMAL) };
    if (r.0 as isize) > 32 {
        return;
    }
    let ps = to_wide_z("powershell.exe");
    let none = to_wide_z("-NoLogo");
    let r = unsafe { ShellExecuteW(Some(w.h), pcw(&open), pcw(&ps), pcw(&none), dir_p, SW_SHOWNORMAL) };
    if (r.0 as isize) <= 32 {
        fm_status(w, "The terminal could not be opened", true);
    }
}

fn folder_options(w: &mut FmWin) {
    let open = to_wide_z("open");
    let exe = to_wide_z("rundll32.exe");
    let args = to_wide_z("shell32.dll,Options_RunDLL 0");
    unsafe {
        let _ = ShellExecuteW(Some(w.h), pcw(&open), pcw(&exe), pcw(&args), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn add(menu: HMENU, id: usize, label: &str, checked: bool, enabled: bool) {
    let s = to_wide_z(label);
    let mut f = MF_STRING;
    if checked {
        f |= MF_CHECKED;
    }
    if !enabled {
        f |= MF_GRAYED;
    }
    let _ = unsafe { AppendMenuW(menu, f, id, pcw(&s)) };
}

fn sep(menu: HMENU) {
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
}

// ---- Explorer contextual commands (2026-11-24): Undo, Share, ZIP, Extract, background, rotate ----

/// File paths of the selected items (unquoted). Items without a path (virtual) are skipped.
fn selected_paths(w: &mut FmWin) -> Vec<String> {
    let mut out = Vec::new();
    let Some(fv) = folder_view(w) else { return out };
    let Ok(arr) = (unsafe { fv.GetSelection(false) }) else { return out };
    let arr: IShellItemArray = arr;
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    for i in 0..n {
        if let Ok(it) = unsafe { arr.GetItemAt(i) } {
            if let Ok(s) = unsafe { it.GetDisplayName(SIGDN_FILESYSPATH) } {
                out.push(String::from_utf16_lossy(unsafe { s.as_wide() }));
                unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
            }
        }
    }
    out
}

fn ext_of(p: &str) -> String {
    std::path::Path::new(p).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

const IMAGE_EXTS: [&str; 9] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "jfif", "webp"];

/// Undo (Ctrl+Z) via the DefView "Undo" command (SFVIDM_EDIT_UNDO), same as the old Explorer Edit menu.
fn undo(w: &mut FmWin) {
    use windows::Win32::System::Ole::IOleWindow;
    let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) else { return };
    let Ok(h) = sv.cast::<IOleWindow>().and_then(|o| unsafe { o.GetWindow() }) else { return };
    // SAFETY: h is a DefView window owned by this process.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            h,
            windows::Win32::UI::WindowsAndMessaging::WM_COMMAND,
            Some(WPARAM(0x701B)),
            Some(LPARAM(0)),
        );
    }
}

/// Compress to ZIP like Explorer: create an empty .zip in the active folder, then drop the selection onto the compressed folder
/// (the built-in Windows ZIP handler copies with its own progress dialog).
fn compress_zip(w: &mut FmWin) {
    use windows::Win32::System::Ole::{IDropTarget, DROPEFFECT_COPY};
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{SHCreateItemFromParsingName, BHID_DataObject, BHID_SFUIObject};
    let dir = cur_path(w);
    let paths = selected_paths(w);
    if dir.is_empty() || paths.is_empty() {
        fm_status(w, "Select files or folders in a normal folder first", true);
        return;
    }
    let base = if paths.len() == 1 {
        let p = std::path::Path::new(&paths[0]);
        p.file_stem().or_else(|| p.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        std::path::Path::new(&dir).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Arsip".into())
    };
    let mut zip = std::path::Path::new(&dir).join(format!("{base}.zip"));
    let mut k = 2;
    while zip.exists() {
        zip = std::path::Path::new(&dir).join(format!("{base} ({k}).zip"));
        k += 1;
    }
    // Empty ZIP archive = only the end of central directory record.
    let mut empty = vec![0x50u8, 0x4B, 0x05, 0x06];
    empty.resize(22, 0);
    if std::fs::write(&zip, &empty).is_err() {
        fm_status(w, "A ZIP file cannot be created here", true);
        return;
    }
    let zip_s = zip.to_string_lossy().into_owned();
    let ok = (|| -> Option<()> {
        let fv = folder_view(w)?;
        let arr: IShellItemArray = unsafe { fv.GetSelection(false) }.ok()?;
        let data: IDataObject = unsafe { arr.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }.ok()?;
        let zw = to_wide_z(&zip_s);
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&zw), None::<&IBindCtx>) }.ok()?;
        let dt: IDropTarget = unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject) }.ok()?;
        let pt = windows::Win32::Foundation::POINTL { x: 0, y: 0 };
        let mut eff = DROPEFFECT_COPY;
        unsafe {
            dt.DragEnter(&data, MODIFIERKEYS_FLAGS(0), pt, &mut eff).ok()?;
            eff = DROPEFFECT_COPY;
            dt.Drop(&data, MODIFIERKEYS_FLAGS(0), pt, &mut eff).ok()?;
        }
        Some(())
    })()
    .is_some();
    if ok {
        fm_status(w, &format!("Compressing to {}", zip.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()), false);
    } else {
        let _ = std::fs::remove_file(&zip);
        fm_status(w, "ZIP compression failed", true);
    }
}

/// "See more" menu (⋯) like Windows 11 Explorer, plus terminal and path commands.
pub(crate) fn more_menu(w: &mut FmWin, anchor: RECT) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let has_sel = w.has_sel;
    let fs = !cur_path(w).is_empty();
    let sel = if has_sel { selected_paths(w) } else { Vec::new() };
    let all_ext = |set: &[&str]| !sel.is_empty() && sel.iter().all(|p| set.contains(&ext_of(p).as_str()));
    let zips = all_ext(&["zip"]);
    let images = all_ext(&IMAGE_EXTS);
    add(menu, 20, "Undo\tCtrl+Z", false, true);
    sep(menu);
    add(menu, 21, "Share", false, has_sel);
    add(menu, 22, "Compress to ZIP file", false, fs && !sel.is_empty());
    add(menu, 23, "Extract all...", false, zips && sel.len() == 1);
    if images {
        add(menu, 24, "Set as desktop background", false, sel.len() == 1);
        add(menu, 25, "Rotate right", false, true);
        add(menu, 26, "Rotate left", false, true);
    }
    sep(menu);
    add(menu, 1, "Pin / unpin from Quick access\tCtrl+B", false, true);
    // Rating, tags, services, flat view (Dolphin).
    let rate = unsafe { CreatePopupMenu() }.ok();
    if let Some(rm) = rate {
        for s in 0..=5usize {
            let label = if s == 0 { "Clear rating\tAlt+0".to_string() } else { format!("{}\tAlt+{s}", "★".repeat(s)) };
            add(rm, 40 + s, &label, false, has_sel);
        }
        let t = to_wide_z("Rating");
        let _ = unsafe { AppendMenuW(menu, windows::Win32::UI::WindowsAndMessaging::MF_POPUP, rm.0 as usize, pcw(&t)) };
    }
    add(menu, 46, "Tags...\tCtrl+Shift+K", false, has_sel);
    crate::files::services::append_submenu(menu, 60);
    add(menu, 47, "Flat view (all subfolders)\tCtrl+Shift+F", false, fs);
    add(menu, 48, "Split view\tCtrl+Shift+S", crate::files::split::visible_pair(w).is_some(), true);
    add(menu, 49, "Duplicate here\tCtrl+Shift+D", false, fs && has_sel);
    add(menu, 50, "Full screen\tF11", w.ops.full.is_some(), true);
    sep(menu);
    add(menu, 2, "Select all\tCtrl+A", false, true);
    add(menu, 3, "Select none", false, has_sel);
    add(menu, 4, "Invert selection", false, true);
    sep(menu);
    add(menu, 5, "Copy path\tCtrl+Shift+C", false, true);
    add(menu, 6, "Open in Terminal", false, fs);
    add(menu, 7, "Terminal panel\tCtrl+Shift+`", w.term_on, true);
    sep(menu);
    add(menu, 8, "Preview pane\tAlt+P", pane_on(false), true);
    add(menu, 9, "Details pane\tAlt+Shift+P", pane_on(true), true);
    sep(menu);
    add(menu, 10, "Properties\tAlt+Enter", false, true);
    add(menu, 11, "Options", false, true);
    let pt = screen_pt(w.h, anchor.right, anchor.bottom);
    let id = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | windows::Win32::UI::WindowsAndMessaging::TPM_RIGHTALIGN | TPM_TOPALIGN,
            pt.x,
            pt.y,
            None,
            w.h,
            None,
        )
    }
    .0;
    let _ = unsafe { DestroyMenu(menu) };
    match id {
        1 => crate::files::ops::toggle_pin(w),
        40..=45 => crate::files::props::set_rating(w, (id - 40) as u32),
        46 => crate::files::props::tags_begin(w),
        47 => crate::files::flat::start(w),
        48 => crate::files::split::toggle(w),
        49 => crate::files::ops::duplicate(w),
        50 => crate::files::viewopts::toggle_fullscreen(w),
        60..=99 => crate::files::services::run(w, (id - 60) as usize),
        2 => select_all(w, 0),
        3 => select_all(w, 1),
        4 => select_all(w, 2),
        5 => copy_path(w),
        6 => open_external_terminal(w),
        7 => term_toggle(w),
        8 => pane_toggle(w, false),
        9 => pane_toggle(w, true),
        10 => {
            let bg = !w.has_sel;
            crate::files::bar::fm_run_verb(w, bg, &crate::wide::to_wide("properties"));
        }
        11 => folder_options(w),
        20 => undo(w),
        21 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.ModernShare")),
        22 => compress_zip(w),
        23 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("extract")),
        24 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("setdesktopwallpaper")),
        25 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateright")),
        26 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateleft")),
        _ => {}
    }
}

// ---- panel terminal ----

/// Ctrl+Shift+`: show/hide the terminal panel (the session stays alive while hidden, like Dolphin).
pub(crate) fn term_toggle(w: &mut FmWin) {
    if w.term.0.is_null() {
        let mut dir = cur_path(w);
        if dir.is_empty() {
            dir = std::env::var("USERPROFILE").unwrap_or_default();
        }
        match term::term_open(w.h, &dir, w.dark) {
            Some(h) => w.term = h,
            None => {
                fm_status(w, "The terminal could not be started", true);
                return;
            }
        }
        w.term_on = true;
    } else {
        w.term_on = !w.term_on;
    }
    fm_layout(w);
    if w.term_on {
        term::term_focus(w.term);
        term_follow(w);
    } else if let Some(t) = fm_active(w) {
        fm_focus_view(t);
    }
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

/// The shell in the panel exited (`exit`): close the panel.
pub(crate) fn term_closed(w: &mut FmWin, h: HWND) {
    if w.term != h || w.term.0.is_null() {
        return;
    }
    let had_focus = unsafe { GetFocus() } == w.term;
    unsafe {
        let _ = DestroyWindow(w.term);
    }
    w.term = HWND::default();
    w.term_on = false;
    fm_layout(w);
    if had_focus {
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

/// The active folder changed: the terminal panel follows (when the shell is idle).
pub(crate) fn term_follow(w: &mut FmWin) {
    if w.term.0.is_null() || !w.term_on {
        return;
    }
    let dir = cur_path(w);
    if !dir.is_empty() {
        term::term_sync(w.term, &dir);
    }
}

/// The terminal panel shell changed folders (cd, z, Set-Location): File Explorer follows (2026-11-19).
/// Focus stays in the terminal so the user can keep typing.
pub(crate) fn term_cwd(w: &mut FmWin, path: &str) {
    if w.term.0.is_null() || !w.term_on {
        return;
    }
    let norm = |s: &str| {
        let t = s.trim_end_matches('\\');
        if t.len() == 2 && t.ends_with(':') { format!("{}\\", t) } else { t.to_string() }
    };
    let want = norm(path);
    if want.is_empty() || norm(&cur_path(w)).eq_ignore_ascii_case(&want) {
        return;
    }
    if !std::path::Path::new(&want).is_dir() {
        return;
    }
    let had_focus = unsafe { GetFocus() } == w.term;
    if crate::files::app::fm_navigate(w, &want) && had_focus {
        unsafe {
            let _ = SetFocus(Some(w.term));
        }
    }
}

/// Position the terminal panel (called by fm_layout).
pub(crate) fn term_layout(w: &FmWin) {
    if w.term.0.is_null() {
        return;
    }
    let g = chrome::geo(w);
    unsafe {
        if w.term_on && g.stat_top > g.term_top {
            let _ = MoveWindow(w.term, 0, g.term_top, g.cw, g.stat_top - g.term_top, true);
            let _ = ShowWindow(w.term, SW_SHOW);
        } else {
            let _ = ShowWindow(w.term, SW_HIDE);
        }
    }
}

/// Splitter drag: panel height = distance from the cursor to the status bar (DIP), limited in chrome::geo.
pub(crate) fn split_drag(w: &mut FmWin, y: i32) {
    let g = chrome::geo(w);
    let dpi = g.dpi.max(96);
    let h_px = (g.stat_top - y).max(0);
    let dip = h_px * 96 / dpi;
    let max_dip = ((g.stat_top - g.bar_h) * 96 / dpi - 120).max(80);
    let v = dip.clamp(80, max_dip);
    if v != w.term_h {
        w.term_h = v;
        fm_layout(w);
        unsafe {
            let _ = InvalidateRect(Some(w.h), None, false);
        }
    }
}

/// Default panel height (double-click the splitter).
pub(crate) fn split_reset(w: &mut FmWin) {
    w.term_h = FM_TERMH_DIP;
    fm_layout(w);
}

/// Focus the terminal panel when visible (Ctrl+` from the folder view).
pub(crate) fn term_has_focus(w: &FmWin) -> bool {
    !w.term.0.is_null() && unsafe { GetFocus() } == w.term
}

pub(crate) fn term_focus_toggle(w: &mut FmWin) {
    if w.term.0.is_null() || !w.term_on {
        term_toggle(w);
        return;
    }
    if term_has_focus(w) {
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    } else {
        unsafe {
            let _ = SetFocus(Some(w.term));
        }
    }
}
