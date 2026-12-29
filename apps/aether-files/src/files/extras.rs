//! aetherfiles additions 2026-11-19 (user request: "polish it, 100% like Explorer, add features Windows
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
    CreatePopupMenu, DestroyMenu, DestroyWindow, GetSubMenu, MoveWindow, SendMessageTimeoutW,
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
        crate::files::ops::new_folder(w);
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
        use crate::files::popup::{show_animated_menu, FmMenuItem};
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
                            crate::files::ops::record_transfer(false, created);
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
        crate::files::ops::new_folder(w);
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
    let bmp = match it.cast::<IShellItemImageFactory>() {
        Ok(f) => unsafe { f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY) }.unwrap_or_default(),
        Err(_) => HBITMAP::default(),
    };
    if !bmp.is_invalid() {
        menu_bmp_premultiply(bmp);
    }
    bmp
}

/// Win32 menus draw `hbmpItem` as premultiplied BGRA. Shell image factories may hand back straight alpha
/// (dark halos) or no alpha at all (black box around the glyph), so fix the DIB in place.
pub(crate) fn menu_bmp_premultiply(bmp: HBITMAP) {
    use windows::Win32::Graphics::Gdi::{GetObjectW, DIBSECTION};
    let mut ds = DIBSECTION::default();
    let sz = std::mem::size_of::<DIBSECTION>() as i32;
    // SAFETY: ds is a local DIBSECTION; GetObjectW writes at most sz bytes.
    let got = unsafe { GetObjectW(HGDIOBJ(bmp.0), sz, Some(&mut ds as *mut DIBSECTION as *mut c_void)) };
    if got != sz || ds.dsBm.bmBitsPixel != 32 || ds.dsBm.bmBits.is_null() {
        return;
    }
    let n = (ds.dsBm.bmWidth.max(0) as usize).saturating_mul(ds.dsBm.bmHeight.unsigned_abs() as usize);
    // SAFETY: a 32-bpp DIB section holds width*height u32 pixels at bmBits.
    let px = unsafe { std::slice::from_raw_parts_mut(ds.dsBm.bmBits as *mut u32, n) };
    if !px.iter().any(|&p| (p >> 24) != 0) {
        for p in px.iter_mut() {
            if *p & 0x00FF_FFFF != 0 {
                *p |= 0xFF00_0000;
            }
        }
        return;
    }
    let straight = px.iter().any(|&p| {
        let a = p >> 24;
        ((p >> 16) & 0xFF) > a || ((p >> 8) & 0xFF) > a || (p & 0xFF) > a
    });
    if straight {
        for p in px.iter_mut() {
            let a = *p >> 24;
            let r = (((*p >> 16) & 0xFF) * a + 127) / 255;
            let g = (((*p >> 8) & 0xFF) * a + 127) / 255;
            let b = ((*p & 0xFF) * a + 127) / 255;
            *p = (a << 24) | (r << 16) | (g << 8) | b;
        }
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
        let _ = unsafe { crate::lang::AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(s.as_ptr())) };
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

// ---- Preview / Details pane ----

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
        let on = if ep == windows::Win32::UI::Shell::EP_NavPane
            || ep == EP_PreviewPane
            || ep == EP_DetailsPane
            || ep == EP_STATUS_BAR
            || ep == EP_COMMANDS
            || ep == EP_COMMANDS_ORGANIZE
            || ep == EP_COMMANDS_VIEW
        {
            // Native lightweight sidebar (Dolphin-style with disk bars), right-side details/preview pane,
            // status bar, and toolbar replace the heavy built-in Shell panes.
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
/// EP_Commands, EP_Commands_Organize, EP_Commands_View (shlguid.h): the command bar.
const EP_COMMANDS: GUID = GUID::from_u128(0xd9745868_ca5f_4a76_91cd_f5a129fbb076);
const EP_COMMANDS_ORGANIZE: GUID = GUID::from_u128(0x72e81700_e3ec_4660_bf24_3c3b7b648806);
const EP_COMMANDS_VIEW: GUID = GUID::from_u128(0x21f7c32d_eeaa_439b_bb51_37b96fd6a943);

/// SID_ExplorerPaneVisibility (shlguid.h); not in the windows crate.
const SID_EXPLORER_PANE_VISIBILITY: GUID = GUID::from_u128(0xe07010ec_bc17_44c0_97b0_46c7c95b9edc);

#[windows::core::implement(windows::Win32::UI::Shell::ICommDlgBrowser)]
struct FmPickFilter;

impl windows::Win32::UI::Shell::ICommDlgBrowser_Impl for FmPickFilter_Impl {
    fn OnDefaultCommand(&self, ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>) -> windows::core::Result<()> {
        // Enter or double-click: a folder opens in this window, files go to the waiting app.
        if let Ok(sv) = ppshv.ok() {
            use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
            // SAFETY: the view's own window and the frame around it.
            let frame = unsafe { sv.GetWindow().map(|v| GetAncestor(v, GA_ROOT)) };
            if frame.is_ok_and(|f| crate::files::ctxmenu::ask_enter_folder(f, sv)) {
                return Ok(());
            }
        }
        let files: Vec<String> = ppshv
            .ok()
            .and_then(|v| v.cast::<IFolderView2>())
            .and_then(|v| unsafe { v.GetSelection(false) })
            .map(|a| paths_of(&a))
            .unwrap_or_default()
            .into_iter()
            .filter(|p| std::path::Path::new(p).is_file())
            .collect();
        if crate::files::picker::accept(files.clone()) {
            return Ok(());
        }
        // Programs are started by the taskbar: it says at once that the file is opening, ignores more clicks, and
        // follows a setup to its end even when this window is closed.
        if let [one] = files.as_slice() {
            if {
                let low = one.trim().trim_matches('"').to_ascii_lowercase();
                crate::apps::is_disk_path(&low) && (low.ends_with(".exe") || low.ends_with(".msi"))
            } {
                // SAFETY: lets the taskbar bring the permission prompt to the front.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY) };
                if crate::shell_ipc::ask_shell_open(one) {
                    return Ok(());
                }
            }
        }
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::S_FALSE))
    }

    fn OnStateChange(&self, _ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>, _change: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn IncludeObject(&self, ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>, pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> windows::core::Result<()> {
        use windows::Win32::UI::Shell::{IShellFolder, SHCreateItemWithParent, SIGDN_PARENTRELATIVEPARSING};
        use windows::Win32::System::SystemServices::SFGAO_FOLDER;
        let show = (|| unsafe {
            let folder: IShellFolder = ppshv.ok().ok()?.cast::<windows::Win32::UI::Shell::IFolderView>().ok()?.GetFolder().ok()?;
            let it: IShellItem = SHCreateItemWithParent(None, &folder, pidl).ok()?;
            if it.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 & SFGAO_FOLDER.0 != 0) {
                return Some(true);
            }
            let n = it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
            let name = n.to_string().ok();
            CoTaskMemFree(Some(n.0 as *const c_void));
            Some(crate::files::picker::allows(&name?))
        })();
        if show == Some(false) {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::S_FALSE));
        }
        Ok(())
    }
}

#[windows::core::implement(IServiceProvider)]
struct FmSite {
    vis: IExplorerPaneVisibility,
    /// Hides files another app's filter doesn't allow; only while choosing a file for that app.
    pick: Option<windows::Win32::UI::Shell::ICommDlgBrowser>,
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
        // SID_SExplorerBrowserFrame
        if let (Some(p), true) = (&self.pick, unsafe { sid.as_ref() } == Some(&windows::Win32::UI::Shell::ICommDlgBrowser::IID)) {
            return unsafe { p.query(riid, ppv) }.ok();
        }
        Err(E_NOINTERFACE.into())
    }
}

/// Attach the pane site to the IExplorerBrowser (before Initialize).
pub(crate) fn panes_attach(eb: &IExplorerBrowser, filter: crate::files::filter::FilterText) {
    let vis: IExplorerPaneVisibility = FmPanes { site: filter.clone() }.into();
    let site: IServiceProvider = FmSite { vis, pick: crate::files::picker::active().then(|| FmPickFilter.into()), filter }.into();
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

pub(crate) fn pane_on(_details: bool) -> bool {
    PANE_DETAILS.load(Ordering::Relaxed) || PANE_PREVIEW.load(Ordering::Relaxed)
}

/// Explicitly turn the right-side Details/Icon pane ON or OFF.
pub(crate) fn pane_set(w: &mut FmWin, on: bool) {
    PANE_DETAILS.store(on, Ordering::Relaxed);
    PANE_PREVIEW.store(false, Ordering::Relaxed);
    pane_settings_save();
    crate::files::app::fm_layout(w);
    crate::files::bar::fm_refresh_selection(w);
    let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
}

/// Alt+P / Alt+Shift+P: cleanly toggle the single right-side Details/Icon pane ON or OFF.
pub(crate) fn pane_toggle(w: &mut FmWin, _details: bool) {
    let currently_on = PANE_DETAILS.load(Ordering::Relaxed) || PANE_PREVIEW.load(Ordering::Relaxed);
    pane_set(w, !currently_on);
}

const PANE_KEY: &str = "Software\\AetherRS\\Files";

/// Load the saved pane state (HKCU\Software\AetherRS\Files: Preview, Details). Details defaults ON.
pub(crate) fn pane_settings_load() {
    PANE_PREVIEW.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Preview").unwrap_or(0) == 1, Ordering::Relaxed);
    PANE_DETAILS.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Details").unwrap_or(1) == 1, Ordering::Relaxed);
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
    // Explorer broadcasts "ShellState"; folder views (aetherfiles' too) re-read the settings.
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
    crate::files::state::pidl_to_path(t.cur).unwrap_or_default()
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
            if !ok {
                let _ = windows::Win32::Foundation::GlobalFree(Some(hg));
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Format variants for Advanced Copy Path (`B1` / `71-1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyPathKind {
    Quoted,
    Unquoted,
    FileName,
    ParentDir,
    FileUri,
    WslPath,
}

/// Format a filesystem path according to `CopyPathKind`.
pub fn format_path_as(path: &std::path::Path, kind: CopyPathKind) -> String {
    let raw = path.to_string_lossy();
    match kind {
        CopyPathKind::Quoted => format!("\"{raw}\""),
        CopyPathKind::Unquoted => raw.into_owned(),
        CopyPathKind::FileName => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.into_owned()),
        CopyPathKind::ParentDir => path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.into_owned()),
        CopyPathKind::FileUri => {
            let slash = raw.replace('\\', "/");
            let mut enc = String::with_capacity(slash.len() + 16);
            enc.push_str("file:///");
            for b in slash.trim_start_matches('/').bytes() {
                match b {
                    b' ' => enc.push_str("%20"),
                    b'#' => enc.push_str("%23"),
                    b'%' => enc.push_str("%25"),
                    b'?' => enc.push_str("%3F"),
                    _ => enc.push(b as char),
                }
            }
            enc
        }
        CopyPathKind::WslPath => {
            let b = raw.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                let drive = (b[0] as char).to_ascii_lowercase();
                let rest = raw[2..].replace('\\', "/");
                let rest = rest.trim_start_matches('/');
                if rest.is_empty() {
                    format!("/mnt/{drive}")
                } else {
                    format!("/mnt/{drive}/{rest}")
                }
            } else {
                raw.replace('\\', "/")
            }
        }
    }
}

/// Copy paths of the selected items (or active folder) in any `CopyPathKind` format (`B1`).
pub(crate) fn copy_path_as(w: &mut FmWin, kind: CopyPathKind) {
    let mut out: Vec<String> = Vec::new();
    if let Some(fv) = folder_view(w) {
        if let Ok(arr) = unsafe { fv.GetSelection(false) } {
            let arr: IShellItemArray = arr;
            let n = unsafe { arr.GetCount() }.unwrap_or(0);
            for i in 0..n {
                if let Ok(it) = unsafe { arr.GetItemAt(i) } {
                    if let Ok(s) = unsafe { it.GetDisplayName(SIGDN_FILESYSPATH) } {
                        let p = String::from_utf16_lossy(unsafe { s.as_wide() });
                        out.push(format_path_as(std::path::Path::new(&p), kind));
                        unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
                    }
                }
            }
        }
    }
    if out.is_empty() {
        let p = cur_path(w);
        if !p.is_empty() {
            out.push(format_path_as(std::path::Path::new(&p), kind));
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

/// Ctrl+Shift+C: copy the paths of the selected items (quoted, one per line) or the active folder, like "Copy as path".
pub(crate) fn copy_path(w: &mut FmWin) {
    copy_path_as(w, CopyPathKind::Quoted);
}

/// "Open in Terminal": launches the user's configured default terminal in the active folder.
pub(crate) fn open_external_terminal(w: &mut FmWin) {
    let dir = cur_path(w);
    if !crate::terminal_shell::open_external(Some(w.h), &dir, false) {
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
    let _ = unsafe { crate::lang::AppendMenuW(menu, f, id, pcw(&s)) };
}

fn sep(menu: HMENU) {
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
}

// ---- Explorer contextual commands: Undo, Share, ZIP, Extract, background, rotate ----

/// File paths of the selected items (unquoted). Items without a path (virtual) are skipped.
/// Read the folder again (the file type filter changed).
pub(crate) fn refresh_view(w: &mut FmWin) {
    if let Some(v) = crate::files::app::fm_active(w).and_then(|t| crate::files::app::fm_current_view(t)) {
        // SAFETY: live shell view of this window.
        let _ = unsafe { v.Refresh() };
    }
}

pub(crate) fn selected_paths(w: &mut FmWin) -> Vec<String> {
    let Some(fv) = folder_view(w) else { return Vec::new() };
    unsafe { fv.GetSelection(false) }.map(|a| paths_of(&a)).unwrap_or_default()
}

fn paths_of(arr: &IShellItemArray) -> Vec<String> {
    let mut out = Vec::new();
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

/// Undo (Ctrl+Z): undo tracked File Explorer actions (Delete via Recycle Bin, Move, Copy, Rename, New)
/// first, or fall back to DefView's built-in "Undo" command (SFVIDM_EDIT_UNDO).
pub(crate) fn undo(w: &mut FmWin) {
    use windows::Win32::System::Ole::IOleWindow;
    if crate::files::ops::undo_tracked(w) {
        return;
    }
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

/// Pack what is selected into a ZIP file beside it.
fn compress_zip(w: &mut FmWin) {
    let paths: Vec<std::path::PathBuf> = selected_paths(w).into_iter().map(Into::into).collect();
    if paths.is_empty() {
        fm_status(w, "Select files or folders in a normal folder first", true);
        return;
    }
    let frame = w.h.0 as isize;
    crate::files::archive::compress(crate::files::archive::Kind::Zip, paths, move |t, bad| crate::files::wndproc::post_note(frame, t, bad));
}

// "See more" menu (⋯) like Windows 11 Explorer, plus terminal and path commands.
// ---- Recycle Bin: Restore selected / Restore all / Empty, like Windows 11 Explorer ----

const RECYCLE_BIN_PARSE: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

thread_local! {
    /// (pidl pointer, pidl size, result) of the last check, so painting does not query the shell each frame.
    static BIN_CACHE: std::cell::Cell<(usize, u32, bool)> = const { std::cell::Cell::new((0, 0, false)) };
}

/// The active tab shows the Recycle Bin.
pub(crate) fn in_recycle_bin(w: &FmWin) -> bool {
    use windows::Win32::UI::Shell::{ILGetSize, SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING};
    if w.tabs.n <= 0 || w.tabs.active < 0 {
        return false;
    }
    let Some(t) = w.tab.get(w.tabs.active as usize) else { return false };
    if t.cur.is_null() {
        return false;
    }
    let key = (t.cur as usize, unsafe { ILGetSize(Some(t.cur)) });
    let (p, n, hit) = BIN_CACHE.with(|c| c.get());
    if (p, n) == key {
        return hit;
    }
    // SAFETY: t.cur is a valid absolute pidl owned by the tab; the returned string is freed below.
    let hit = unsafe { SHGetNameFromIDList(t.cur, SIGDN_DESKTOPABSOLUTEPARSING) }
        .map(|s| {
            let v = String::from_utf16_lossy(unsafe { s.as_wide() });
            unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
            v.eq_ignore_ascii_case(RECYCLE_BIN_PARSE)
        })
        .unwrap_or(false);
    BIN_CACHE.with(|c| c.set((key.0, key.1, hit)));
    hit
}

fn recycle_items(has_sel: bool) -> Vec<crate::files::popup::FmMenuItem> {
    use crate::files::popup::FmMenuItem;
    vec![
        FmMenuItem::action(60, "\u{E7A7}", "Restore the selected items", "", false, has_sel),
        FmMenuItem::action(61, "\u{E777}", "Restore all items", "", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(62, "\u{E74D}", "Empty Recycle Bin", "", false, true),
        FmMenuItem::action(63, "\u{E946}", "Recycle Bin properties", "", false, true),
    ]
}

/// Run a Recycle Bin command (ids 60..=63). Returns false for other ids.
fn recycle_cmd(w: &mut FmWin, id: i64) -> bool {
    use crate::wide::to_wide;
    match id {
        60 => crate::files::bar::fm_run_verb(w, false, &to_wide("undelete")),
        61 => {
            crate::files::ops::select_all(w, false);
            crate::files::bar::fm_run_verb(w, false, &to_wide("undelete"));
        }
        62 => {
            crate::files::ops::mark_shell_op();
            // SAFETY: w.h is our window; null root = every drive. Windows shows its own confirmation and progress.
            let _ = unsafe { windows::Win32::UI::Shell::SHEmptyRecycleBinW(Some(w.h), PCWSTR::null(), 0) };
            crate::files::bar::fm_nav_refresh(w);
        }
        63 => crate::files::bar::fm_run_verb(w, true, &to_wide("properties")),
        _ => return false,
    }
    true
}

/// Toolbar "Restore" dropdown shown in place of "New" inside the Recycle Bin.
pub(crate) fn recycle_menu(w: &mut FmWin, anchor: RECT) {
    let items = recycle_items(w.has_sel);
    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    if let Some(id) = crate::files::popup::show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) {
        recycle_cmd(w, id as i64);
    }
}

/// The guide has a window of its own: it opens once this window is free again.
pub(crate) fn ask_guide(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_HELP};
    // SAFETY: posts to a window of this process; without the data of F1 it is only a wish for help.
    let _ = unsafe { PostMessageW(Some(h), WM_HELP, WPARAM(0), LPARAM(0)) };
}

pub(crate) fn more_menu(w: &mut FmWin, anchor: RECT) {
    use crate::files::popup::{show_animated_menu, FmMenuItem};
    let has_sel = w.has_sel;
    let fs = !cur_path(w).is_empty();
    let sel = if has_sel { selected_paths(w) } else { Vec::new() };
    let all_ext = |set: &[&str]| !sel.is_empty() && sel.iter().all(|p| set.contains(&ext_of(p).as_str()));
    let zips = all_ext(&["zip"]);
    let images = all_ext(&IMAGE_EXTS);

    let mut items = if in_recycle_bin(w) {
        let mut v = recycle_items(has_sel);
        v.push(FmMenuItem::sep());
        v
    } else {
        Vec::new()
    };
    items.extend([
        FmMenuItem::action(20, "\u{E7A7}", "Undo", "Ctrl+Z", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(21, "\u{E72D}", "Share", "", false, has_sel),
        FmMenuItem::action(22, "\u{F012}", "Compress to ZIP file", "", false, fs && !sel.is_empty()),
        FmMenuItem::action(23, "\u{E8DE}", "Extract all...", "", false, zips && sel.len() == 1),
    ]);
    if images {
        items.push(FmMenuItem::action(24, "\u{EB9F}", "Set as desktop background", "", false, sel.len() == 1));
        items.push(FmMenuItem::action(25, "\u{E7AD}", "Rotate right", "", false, true));
        items.push(FmMenuItem::action(26, "\u{E7A7}", "Rotate left", "", false, true));
    }
    items.extend([
        FmMenuItem::sep(),
        FmMenuItem::action(1, "\u{E718}", "Pin / unpin from Quick access", "Ctrl+B", false, true),
        FmMenuItem::action(47, "\u{E8FD}", "Flat view (all subfolders)", "Ctrl+Shift+F", false, fs),
        FmMenuItem::action(48, "\u{E89F}", "Split view", "Ctrl+Shift+S", crate::files::split::visible_pair(w).is_some(), true),
        FmMenuItem::action(49, "\u{E8C8}", "Duplicate here", "Ctrl+Shift+D", false, fs && has_sel),
        FmMenuItem::action(50, "\u{E740}", "Full screen", "F11", w.ops.full.is_some(), true),
        FmMenuItem::action(59, "\u{E897}", "Help", "F1", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(2, "\u{E8B3}", "Select all", "Ctrl+A", false, true),
        FmMenuItem::action(3, "\u{E8E6}", "Select none", "", false, has_sel),
        FmMenuItem::action(4, "\u{E8AB}", "Invert selection", "", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(5, "\u{E8C8}", "Copy path", "Ctrl+Shift+C", false, true),
        FmMenuItem::action(6, "\u{E756}", "Open in Terminal", "", false, fs),
        FmMenuItem::action(7, "\u{E756}", "Terminal panel", "F4", w.term_on, true),
        FmMenuItem::action(51, "\u{E8EC}", "Top toolbar Tags button", "", w.tags_bar, true),
        FmMenuItem::sep(),
        FmMenuItem::action(10, "\u{E946}", "Properties", "Alt+Enter", false, true),
        FmMenuItem::action(12, "\u{E8CE}", "Map network drive...", "", false, true),
        FmMenuItem::action(13, "\u{E8CD}", "Disconnect network drive...", "", false, true),
        FmMenuItem::action(11, "\u{E713}", "Options", "", false, true),
    ]);

    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    let Some(id) = show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) else {
        return;
    };
    match id {
        1 => crate::files::ops::toggle_pin(w),
        47 => crate::files::flat::start(w),
        48 => crate::files::split::toggle(w),
        49 => crate::files::ops::duplicate(w),
        50 => crate::files::viewopts::toggle_fullscreen(w),
        59 => ask_guide(w.h),
        51 => {
            w.tags_bar = !w.tags_bar;
            let st = crate::ini::IniStore::new();
            let _ = st.set("files", "tags_bar", if w.tags_bar { "1" } else { "0" });
            let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
        }
        2 => select_all(w, 0),
        3 => select_all(w, 1),
        4 => select_all(w, 2),
        5 => copy_path(w),
        6 => open_external_terminal(w),
        7 => term_toggle(w),
        10 => {
            let bg = !w.has_sel;
            crate::files::bar::fm_run_verb(w, bg, &crate::wide::to_wide("properties"));
        }
        11 => folder_options(w),
        12 | 13 => crate::files::navdrop::network_drive_dialog(w.h, id == 12),
        60..=63 => {
            recycle_cmd(w, id as i64);
        }
        20 => undo(w),
        21 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.ModernShare")),
        22 => compress_zip(w),
        23 => {
            let frame = w.h.0 as isize;
            if let Some(p) = selected_paths(w).into_iter().next() {
                crate::files::archive::extract(p.into(), move |t, bad| crate::files::wndproc::post_note(frame, t, bad));
            }
        }
        24 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("setdesktopwallpaper")),
        25 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateright")),
        26 => crate::files::bar::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateleft")),
        _ => {}
    }
}

/// Top-toolbar Tags dropdown menu (synced 100% with sidebar Tags and `%LOCALAPPDATA%\AetherRS\file-tags.ini`).
pub(crate) fn tags_menu(w: &mut FmWin, anchor: RECT) {
    use crate::files::popup::{show_animated_menu, FmMenuItem};
    let all_tags = crate::files::tags::list_tags();
    let sel = selected_paths(w);
    let mut items = Vec::new();
    items.push(FmMenuItem::header("Open tagged files"));
    for (i, td) in all_tags.iter().enumerate() {
        items.push(FmMenuItem::tag(100 + i, td.color, &td.name, td.count));
    }
    if !sel.is_empty() && !all_tags.is_empty() {
        items.push(FmMenuItem::sep());
        items.push(FmMenuItem::header("Tag selected"));
        let first_p = std::path::Path::new(&sel[0]);
        for (i, td) in all_tags.iter().enumerate() {
            let on = crate::files::tags::has_tag(&td.name, first_p);
            items.push(FmMenuItem::action(300 + i, "\u{E8EC}", &td.name, "", on, true));
        }
    }
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(201, "\u{E710}", "New custom tag on selected...", "", false, !sel.is_empty()));
    items.push(FmMenuItem::action(203, "\u{E70F}", "Manage tags...", "", false, true));
    items.push(FmMenuItem::action(204, "\u{E790}", "Highlight tagged files", "", crate::files::tags::highlights_enabled(), true));
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(202, "\u{ED1A}", "Hide Tags button", "", false, true));

    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    let Some(id) = show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) else {
        return;
    };
    if id >= 100 && id < 100 + all_tags.len() {
        let tag_url = format!("aether-tag://{}", all_tags[id - 100].name);
        crate::files::app::fm_navigate_to(w, &tag_url, true);
    } else if id >= 300 && id < 300 + all_tags.len() {
        let tag_name = &all_tags[id - 300].name;
        for p in &sel {
            let _ = crate::files::tags::toggle_tag(tag_name, std::path::Path::new(p));
        }
        crate::files::sidebar::refresh_drives(w.sidebar);
        crate::files::bar::fm_refresh_selection(w);
    } else if id == 201 {
        if let Some(name) = crate::app_frame::prompt_text(w.h, "New Custom Tag", "Enter tag name:", "") {
            let name = name.trim();
            if !name.is_empty() {
                for p in &sel {
                    let _ = crate::files::tags::add_custom_tag(name, std::path::Path::new(p));
                }
                crate::files::sidebar::refresh_drives(w.sidebar);
                crate::files::bar::fm_refresh_selection(w);
            }
        }
    } else if id == 203 {
        crate::files::tags::show_manager(w.h);
    } else if id == 204 {
        let next = !crate::files::tags::highlights_enabled();
        crate::files::tags::set_highlights_enabled(next);
    } else if id == 202 {
        w.tags_bar = false;
        let st = crate::ini::IniStore::new();
        let _ = st.set("files", "tags_bar", "0");
        let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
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
    } else {
        term_release_hold(w.h);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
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
    term_release_hold(w.h);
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

std::thread_local! {
    /// Per-frame temporary focus hold so ExplorerBrowser's async `OnViewCreated` / `OnNavigationComplete` /
    /// `IShellView::Refresh` cannot steal keyboard focus out of the F4 terminal after `cd` or file commands.
    /// Stored outside `FmWin` so reentrant COM callbacks can query it safely while `FmWin` is borrowed.
    static TERM_HOLD: std::cell::RefCell<std::collections::HashMap<isize, (HWND, std::time::Instant)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn term_hold_focus(frame: HWND, term: HWND, ms: u64) {
    if frame.0.is_null() || term.0.is_null() {
        return;
    }
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    TERM_HOLD.with(|m| {
        m.borrow_mut().insert(frame.0 as isize, (term, until));
    });
}

pub(crate) fn term_release_hold(frame: HWND) {
    TERM_HOLD.with(|m| {
        m.borrow_mut().remove(&(frame.0 as isize));
    });
}

/// Returns the terminal HWND if a focus-protection hold is currently active for `frame`.
pub(crate) fn term_held_hwnd(frame: HWND) -> Option<HWND> {
    let now = std::time::Instant::now();
    TERM_HOLD.with(|m| {
        let mut map = m.borrow_mut();
        let &(term, until) = map.get(&(frame.0 as isize))?;
        if now > until || unsafe { !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(term).as_bool() } {
            map.remove(&(frame.0 as isize));
            return None;
        }
        Some(term)
    })
}

/// True when `frame`'s built-in terminal currently owns focus OR is under an active focus-hold window.
/// Safe to call inside reentrant COM callbacks (`OnViewCreated`) without borrowing `FmWin`.
pub(crate) fn term_wants_focus(frame: HWND) -> Option<HWND> {
    if let Some(th) = term_held_hwnd(frame) {
        return Some(th);
    }
    let f = unsafe { GetFocus() };
    if f.0.is_null() {
        return None;
    }
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetAncestor(f, windows::Win32::UI::WindowsAndMessaging::GA_ROOT) } != frame {
        return None;
    }
    let mut cls = [0u16; 32];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(f, &mut cls) }.max(0) as usize;
    if String::from_utf16_lossy(&cls[..n.min(cls.len())]) == "AetherRSFilesTerm" {
        return Some(f);
    }
    None
}

/// The terminal panel shell changed folders (cd, z, Set-Location): File Explorer follows.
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
    let had_focus = term_has_focus(w) || term_held_hwnd(w.h) == Some(w.term);
    if had_focus {
        term_hold_focus(w.h, w.term, 1500);
    }
    if crate::files::app::fm_navigate(w, &want) && had_focus {
        unsafe {
            let _ = SetFocus(Some(w.term));
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(w.term),
                term::WM_TERM_REFOCUS,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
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
        term_release_hold(w.h);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    } else {
        unsafe {
            let _ = SetFocus(Some(w.term));
        }
    }
}
