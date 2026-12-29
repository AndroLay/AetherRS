//! Desktop icons for shell mode (AetherRS's window "Progman", `core_c3b::desk_proc`).
//! They behave like Explorer's:
//! - The content comes from the shell's Desktop namespace (`SHGetDesktopFolder` + EnumObjects): the user's and the
//!   public Desktop together, names follow the setting that hides extensions, system icons (Recycle Bin, This PC,
//!   Network, Control Panel, user folder) follow "Desktop icon settings" (HideDesktopIcons\NewStartPanel), and "Show
//!   desktop icons" (Advanced\HideIcons) is respected.
//! - Icon and cell sizes follow the DPI and the system's metrics; sharp icons from IShellItemImageFactory
//!   (premultiplied alpha), the shortcut arrow from the stock icon, the system's icon title font, and transparent
//!   highlights for hover and selection.
//! - The original shell menu for each icon (IContextMenu3: Open with, Send to, etc.), multiple selection (Ctrl/Shift,
//!   selection box), keyboard (Enter, Delete, F2, F5, arrows, Ctrl+A/C/X/V, Alt+Enter, menu key), renaming in place,
//!   dragging out (SHDoDragDrop) and dropping on the desktop or an icon (IDropTarget passed on).
//! - Updates through SHChangeNotifyRegister (shell messages; an own ReadDirectoryChangesW once leaked requests and
//!   froze the PC). Icons are arranged automatically.

use super::hotkeys::shell_open;
use super::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::time::Instant;
use windows::core::{implement, PCSTR, PSTR};
use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, CLSID_NewMenu, DefSubclassProc, IContextMenu, IContextMenu2, IContextMenu3,
    IDropTargetHelper, IEnumIDList, IShellExtInit, IShellFolder, IShellItem, IShellItemImageFactory, ILClone,
    ILFree, RemoveWindowSubclass, SHBindToParent, SHChangeNotifyDeregister, SHChangeNotifyEntry,
    SHChangeNotifyRegister, SHCreateItemFromIDList, SHDoDragDrop, SHEmptyRecycleBinW, SHGetDesktopFolder,
    SHGetKnownFolderIDList, SHGetKnownFolderPath, SHGetPathFromIDListW, SHGetStockIconInfo, SHParseDisplayName,
    SetWindowSubclass, StrCmpLogicalW, StrRetToStrW, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX,
    FOLDERID_Desktop, FOLDERID_PublicDesktop, KF_FLAG_DEFAULT, SHCNRF_SOURCE, SHGDNF, SHGSI_ICONLOCATION,
    SHSTOCKICONINFO, SIID_LINK, SIIGBF_ICONONLY,
};

/// The Recycle Bin's address. aetherfiles opens it with SHParseDisplayName, without Explorer.
pub const RECYCLE_PATH: &str = "shell:::{645FF040-5081-101B-9F08-00AA002F954E}";
const RECYCLE_CLSID: &str = "{645FF040-5081-101B-9F08-00AA002F954E}";

/// Most icons, so that the grid doesn't run far off the screen.
const MAX_ICONS: usize = 400;
/// The shell's change message to the desktop window (SHChangeNotifyRegister).
pub const WM_DESK_NOTIFY: u32 = WM_APP + 0x3D1;
/// The desktop window's timer: reloads a little after a message (joins several changes).
pub const T_DESK_RELOAD: usize = 0xD35C;
/// Ids of the shell menu's commands (idCmdFirst..idCmdLast).
const CM_FIRST: u32 = 1;
const CM_LAST: u32 = 0x7FFF;
/// Menu ids for "New" on the desktop background (CLSID_NewMenu).
const NEW_FIRST: u32 = 0x1000;
const NEW_LAST: u32 = 0x1FFF;

// SFGAO_* (Win32 values) as numbers, so that they don't depend on the binding's type.
const SFGAO_LINK: u32 = 0x0001_0000;
const SFGAO_STREAM: u32 = 0x0040_0000;
const SFGAO_FOLDER: u32 = 0x2000_0000;
const SFGAO_FILESYSTEM: u32 = 0x4000_0000;
// SHGDN_*
const SHGDN_NORMAL: u32 = 0;
const SHGDN_INFOLDER: u32 = 1;
const SHGDN_FOREDITING: u32 = 0x1000;
const SHGDN_FORPARSING: u32 = 0x8000;
// SHCONTF_*
const SHCONTF_FOLDERS: u32 = 0x20;
const SHCONTF_NONFOLDERS: u32 = 0x40;
// CMF_* and CMIC_MASK_*
const CMF_NORMAL: u32 = 0;
const CMF_DEFAULTONLY: u32 = 0x1;
const CMF_CANRENAME: u32 = 0x10;
const CMF_EXTENDEDVERBS: u32 = 0x100;
const CMIC_MASK_UNICODE: u32 = 0x4000;
const CMIC_MASK_SHIFT_DOWN: u32 = 0x1000_0000;
const CMIC_MASK_CONTROL_DOWN: u32 = 0x4000_0000;
const CMIC_MASK_PTINVOKE: u32 = 0x2000_0000;
const GCS_VERBW: u32 = 4;
// SHCNE_*
const SHCNE_CREATE: i32 = 0x2;
const SHCNE_MKDIR: i32 = 0x8;
const SHCNE_ALLEVENTS: i32 = 0x7FFF_FFFF;
const CF_HDROP: u32 = 15;

/// One desktop icon. `pidl` is relative to the Desktop (so also absolute) and belongs to this icon.
struct DeskIcon {
    label: String,
    /// Parsing name: a file system path, or "::{CLSID}" for a virtual item.
    path: String,
    pidl: *mut ITEMIDLIST,
    attrs: u32,
    /// A premultiplied 32 bpp bitmap as large as the icon; belongs to this icon.
    bmp: HBITMAP,
    /// Size and time of the file when `bmp` was made; 0 = always read again (virtual items such as the bin).
    stamp: u64,
    selected: bool,
    x: i32,
    y: i32,
}

impl DeskIcon {
    fn is_folder(&self) -> bool {
        self.attrs & SFGAO_FOLDER != 0 && self.attrs & SFGAO_STREAM == 0
    }
    fn is_link(&self) -> bool {
        self.attrs & SFGAO_LINK != 0
    }
}

impl Drop for DeskIcon {
    fn drop(&mut self) {
        // SAFETY: pidl and bmp belong to this icon and aren't used after the drop.
        unsafe {
            if !self.pidl.is_null() {
                ILFree(Some(self.pidl));
            }
            if !self.bmp.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            }
        }
    }
}

/// Sizes that follow the DPI. Worked out again on every reload.
#[derive(Clone, Copy)]
struct Metrics {
    icon_px: i32,
    cell_w: i32,
    cell_h: i32,
    line_h: i32,
    margin: i32,
    pad: i32,
    font: HFONT,
    /// The shortcut arrow, as large as the icon (belongs to the module).
    link: HICON,
}

/// Selection box: start point, current point (client coordinates), and the selection before it.
struct Marquee {
    start: POINT,
    cur: POINT,
    base: Vec<bool>,
}

/// The left button on an icon: for the drag threshold and a click without a drag.
struct Press {
    pt: POINT,
    idx: usize,
    mods: u32,
}

/// Renaming in place: the edit box and the item's pidl (a copy, freed at the end).
struct Rename {
    edit: HWND,
    pidl: *mut ITEMIDLIST,
    original: String,
}

struct DeskState {
    icons: Vec<DeskIcon>,
    m: Option<Metrics>,
    hover: i32,
    focus: i32,
    anchor: i32,
    marquee: Option<Marquee>,
    press: Option<Press>,
    rename: Option<Rename>,
    tracking_leave: bool,
    notify_id: u32,
    /// After "New": an item made within 8 seconds goes straight into renaming.
    pending_new: Option<Instant>,
    rename_path: Option<String>,
    ole_ok: Option<bool>,
    /// Saved free-position grid slots (`lower_path -> (col, row)`).
    slots: BTreeMap<String, (i32, i32)>,
    slots_loaded: bool,
    /// Active internal desktop-icon drag: `(start_client_pt, Vec<(lower_path, orig_col, orig_row)>)`.
    internal_drag: Option<(POINT, Vec<(String, i32, i32)>)>,
}

static DESK_STATE: SyncCell<RefCell<DeskState>> = SyncCell::new(RefCell::new(DeskState {
    icons: Vec::new(),
    m: None,
    hover: -1,
    focus: -1,
    anchor: -1,
    marquee: None,
    press: None,
    rename: None,
    tracking_leave: false,
    notify_id: 0,
    pending_new: None,
    rename_path: None,
    ole_ok: None,
    slots: BTreeMap::new(),
    slots_loaded: false,
    internal_drag: None,
}));

thread_local! {
    /// The shell menu that is open; menu messages are passed to it (Open with, Send to, New).
    static ACTIVE_CM: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
    /// The registered drop target (RegisterDragDrop holds its own reference).
    static DROP_TARGET: RefCell<Option<IDropTarget>> = const { RefCell::new(None) };
}

fn desk_hwnd() -> HWND {
    DESK.get()
}

fn scale(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

// ---------------------------------------------------------------- namespace Desktop

fn desktop_folder() -> Option<IShellFolder> {
    // SAFETY: only needs COM on this thread (RoInitialize in w_win_main).
    unsafe { SHGetDesktopFolder() }.ok()
}

fn display_name(sf: &IShellFolder, pidl: *const ITEMIDLIST, flags: u32) -> String {
    let mut sr: STRRET = unsafe { zeroed() };
    // SAFETY: pidl belongs to the caller and lives during the call; the string is freed with CoTaskMemFree.
    unsafe {
        if sf.GetDisplayNameOf(pidl, SHGDNF(flags), &mut sr).is_err() {
            return String::new();
        }
        let mut p = PWSTR::null();
        if StrRetToStrW(&mut sr, Some(pidl), &mut p).is_err() || p.is_null() {
            return String::new();
        }
        let s = from_pcwstr(p.0);
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn known_folder_path(id: &GUID) -> Option<String> {
    // SAFETY: the string is freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = from_pcwstr(p.0);
        CoTaskMemFree(Some(p.0 as *const c_void));
        (!s.is_empty()).then_some(s)
    }
}

fn desktop_dirs() -> Vec<String> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop]
        .into_iter()
        .filter_map(known_folder_path)
        .map(|s| s.trim_end_matches('\\').to_lowercase())
        .collect()
}

/// A virtual icon is shown when HideDesktopIcons\NewStartPanel\{CLSID} = 0. Without a value only the Recycle Bin is
/// shown (the Windows default).
fn virtual_visible(clsid: &str) -> bool {
    let k = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel";
    match reg::get_dword(k, clsid) {
        Some(v) => v == 0,
        None => clsid.eq_ignore_ascii_case(RECYCLE_CLSID),
    }
}

/// "Show desktop icons" (Explorer\Advanced\HideIcons = 1 hides them all).
pub fn desk_icons_hidden() -> bool {
    reg::get_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", "HideIcons") == Some(1)
}

pub fn desk_icons_set_hidden(hide: bool) {
    let _ = reg::set_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
        "HideIcons",
        u32::from(hide),
    );
    desk_icons_reload();
}

/// The logical icon size (32 small, 48 medium, 96 large) in HKCU\Software\AetherRS DeskIconSize.
pub fn desk_icon_size() -> i32 {
    match reg::our_dword("DeskIconSize") {
        32 => 32,
        96 => 96,
        _ => 48,
    }
}

pub fn desk_set_icon_size(px: i32) {
    let _ = reg::set_our_dword("DeskIconSize", px as u32);
    desk_icons_reload();
}

/// Lists the Desktop's items by Explorer's rules. Gives (label, path, pidl owned by the caller, attributes).
fn enumerate() -> Vec<(String, String, *mut ITEMIDLIST, u32)> {
    let mut out = Vec::new();
    if desk_icons_hidden() {
        return out;
    }
    let Some(sf) = desktop_folder() else { return out };
    let dirs = desktop_dirs();
    let mut en: Option<IEnumIDList> = None;
    // SAFETY: the shell fills in en; the owner HWND may be null.
    let hr = unsafe { sf.EnumObjects(desk_hwnd(), SHCONTF_FOLDERS | SHCONTF_NONFOLDERS, &mut en) };
    let Some(en) = en.filter(|_| hr.is_ok()) else { return out };
    loop {
        let mut one: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
        let mut got = 0u32;
        // SAFETY: one slot; the caller owns the pidl.
        if unsafe { en.Next(&mut one, Some(&mut got)) } != S_OK || got == 0 || one[0].is_null() {
            break;
        }
        let pidl = one[0];
        let path = display_name(&sf, pidl, SHGDN_FORPARSING);
        let keep = if let Some(rest) = path.strip_prefix("::") {
            virtual_visible(rest)
        } else {
            let parent = path.rsplit_once('\\').map(|(p, _)| p.to_lowercase()).unwrap_or_default();
            dirs.contains(&parent)
        };
        if !keep || out.len() >= MAX_ICONS {
            // SAFETY: the pidl is ours and no longer used.
            unsafe { ILFree(Some(pidl)) };
            continue;
        }
        let mut attrs: u32 = SFGAO_FOLDER | SFGAO_STREAM | SFGAO_LINK | SFGAO_FILESYSTEM;
        let arr = [pidl as *const ITEMIDLIST];
        // SAFETY: one child pidl of this folder.
        if unsafe { sf.GetAttributesOf(&arr, &mut attrs) }.is_err() {
            attrs = 0;
        }
        let label = display_name(&sf, pidl, SHGDN_NORMAL);
        out.push((label, path, pidl, attrs));
    }
    // System icons first (like Explorer), then by name.
    out.sort_by(|a, b| {
        let va = a.1.starts_with("::");
        let vb = b.1.starts_with("::");
        vb.cmp(&va).then_with(|| {
            let wa = to_wide_z(&a.0);
            let wb = to_wide_z(&b.0);
            // SAFETY: two strings with NUL that live during the call.
            unsafe { StrCmpLogicalW(pcw(&wa), pcw(&wb)) }.cmp(&0)
        })
    });
    out
}

// ---------------------------------------------------------------- metrics, icons

fn build_metrics() -> Metrics {
    let h = desk_hwnd();
    // SAFETY: GetDpiForWindow takes any HWND; 0 when it is invalid.
    let mut dpi = if h.0.is_null() { 0 } else { unsafe { GetDpiForWindow(h) } };
    if dpi == 0 {
        dpi = 96;
    }
    let icon_px = scale(desk_icon_size(), dpi);
    let mut lf: LOGFONTW = unsafe { zeroed() };
    // SAFETY: lf lives during the call; its size is that of SPI_GETICONTITLELOGFONT.
    let ok = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETICONTITLELOGFONT.0,
            size_of::<LOGFONTW>() as u32,
            Some(&mut lf as *mut LOGFONTW as *mut c_void),
            0,
            dpi,
        )
    }
    .is_ok();
    if !ok {
        lf.lfHeight = -scale(12, dpi);
        let face: Vec<u16> = "Segoe UI".encode_utf16().collect();
        lf.lfFaceName[..face.len()].copy_from_slice(&face);
    }
    // SAFETY: lf is valid; the module owns the HFONT (freed in free_metrics).
    let font = unsafe { CreateFontIndirectW(&lf) };
    let mut line_h = scale(16, dpi);
    // SAFETY: a temporary screen DC; the font is selected and put back.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut tm: TEXTMETRICW = zeroed();
        if GetTextMetricsW(dc, &mut tm).as_bool() {
            line_h = tm.tmHeight;
        }
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    // SAFETY: system metrics without pointers.
    let spacing = unsafe { GetSystemMetricsForDpi(SM_CXICONSPACING, dpi) };
    let cell_w = spacing.max(icon_px + scale(30, dpi));
    let pad = scale(4, dpi);
    let cell_h = pad + icon_px + pad + 2 * line_h + pad * 2;
    Metrics { icon_px, cell_w, cell_h, line_h, margin: scale(4, dpi), pad, font, link: link_overlay(icon_px) }
}

fn free_metrics(m: &Metrics) {
    // SAFETY: the objects were made by build_metrics and are no longer used.
    unsafe {
        if !m.font.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(m.font.0));
        }
        if !m.link.0.is_null() {
            let _ = DestroyIcon(m.link);
        }
    }
}

/// The shortcut arrow exactly as large as the icon (the place of the stock icon SIID_LINK, through
/// PrivateExtractIconsW).
fn link_overlay(px: i32) -> HICON {
    let mut sii: SHSTOCKICONINFO = unsafe { zeroed() };
    sii.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
    // SAFETY: cbSize of sii is set.
    if unsafe { SHGetStockIconInfo(SIID_LINK, SHGSI_ICONLOCATION, &mut sii) }.is_err() {
        return HICON::default();
    }
    let mut hi = [HICON::default()];
    // SAFETY: szPath ends with a NUL; the caller owns the HICON.
    let n = unsafe { PrivateExtractIconsW(&sii.szPath, sii.iIcon, px, px, Some(&mut hi), None, 0) };
    if n == 0 || n == u32::MAX {
        return HICON::default();
    }
    hi[0]
}

/// HBITMAP from the image factory -> our own top-down, premultiplied 32 bpp DIB. `src` is always freed.
fn to_premultiplied(src: HBITMAP) -> HBITMAP {
    let mut out = HBITMAP::default();
    // SAFETY: every buffer is as large as its header says; src is freed at the end.
    unsafe {
        let mut bm: BITMAP = zeroed();
        if GetObjectW(HGDIOBJ(src.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void)) != 0
            && bm.bmWidth > 0
            && bm.bmHeight != 0
        {
            let w = bm.bmWidth;
            let h = bm.bmHeight.abs();
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px: Vec<u8> = vec![0; (w * h * 4) as usize];
            let dc = GetDC(None);
            let got = GetDIBits(dc, src, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if got > 0 {
                let any_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
                if !any_alpha {
                    px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                } else if px.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
                    // Not premultiplied yet: multiply the colors with alpha.
                    for p in px.chunks_exact_mut(4) {
                        let a = p[3] as u32;
                        p[0] = (p[0] as u32 * a / 255) as u8;
                        p[1] = (p[1] as u32 * a / 255) as u8;
                        p[2] = (p[2] as u32 * a / 255) as u8;
                    }
                }
                let mut bits: *mut c_void = std::ptr::null_mut();
                if let Ok(b) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                    if !bits.is_null() {
                        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
                        out = b;
                    } else {
                        let _ = DeleteObject(HGDIOBJ(b.0));
                    }
                }
            }
        }
        let _ = DeleteObject(HGDIOBJ(src.0));
    }
    out
}

fn icon_bitmap(pidl: *const ITEMIDLIST, px: i32) -> HBITMAP {
    // SAFETY: an absolute pidl (child of the Desktop) that lives during the call.
    unsafe {
        let Ok(si) = SHCreateItemFromIDList::<IShellItem>(pidl) else { return HBITMAP::default() };
        let Ok(f) = si.cast::<IShellItemImageFactory>() else { return HBITMAP::default() };
        match f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY) {
            Ok(hb) if !hb.0.is_null() => to_premultiplied(hb),
            _ => HBITMAP::default(),
        }
    }
}

// ---------------------------------------------------------------- reload, layout

/// Loads list, metrics and icons again; the selection is kept by path. Called from shell_mode_start, "Refresh", F5
/// and shell messages.
pub fn desk_icons_reload() {
    reload(false);
}

/// Something on the desktop changed: like `desk_icons_reload`, but icons of unchanged files are kept instead of
/// being read from disk again.
fn desk_icons_update() {
    reload(true);
}

fn file_stamp(path: &str) -> u64 {
    if path.starts_with("::") {
        return 0;
    }
    std::fs::metadata(path).map_or(0, |m| {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        t.wrapping_mul(1_099_511_628_211) ^ m.len() | 1
    })
}

fn reload(reuse: bool) {
    if DESK_STATE.borrow().rename.is_some() {
        // Don't replace the list during a rename; it is tried again afterwards.
        schedule_reload(400);
        return;
    }
    ensure_notify();
    ensure_drop_target();
    let m = build_metrics();
    let selected: Vec<String> = {
        let st = DESK_STATE.borrow();
        st.icons.iter().filter(|i| i.selected).map(|i| i.path.to_lowercase()).collect()
    };
    let found = enumerate();
    // Pictures of the icons shown now, if they still have the right size.
    let mut kept: Vec<(String, u64, HBITMAP)> = Vec::new();
    if reuse {
        let mut st = DESK_STATE.borrow_mut();
        if st.m.as_ref().is_some_and(|o| o.icon_px == m.icon_px) {
            for i in st.icons.iter_mut().filter(|i| i.stamp != 0 && !i.bmp.0.is_null()) {
                kept.push((i.path.to_lowercase(), i.stamp, std::mem::take(&mut i.bmp)));
            }
        }
    }
    let mut picture = |path: &str, stamp: u64, pidl: *const ITEMIDLIST| {
        let low = path.to_lowercase();
        match kept.iter().position(|k| stamp != 0 && k.1 == stamp && k.0 == low) {
            Some(k) => kept.swap_remove(k).2,
            None => icon_bitmap(pidl, m.icon_px),
        }
    };
    let fresh: Vec<DeskIcon> = found
        .into_iter()
        .map(|(label, path, pidl, attrs)| (file_stamp(&path), label, path, pidl, attrs))
        .map(|(stamp, label, path, pidl, attrs)| DeskIcon {
            bmp: picture(&path, stamp, pidl),
            stamp,
            selected: selected.contains(&path.to_lowercase()),
            label,
            path,
            pidl,
            attrs,
            x: 0,
            y: 0,
        })
        .collect();
    for (_, _, b) in kept {
        // SAFETY: bitmaps of items that are gone; nothing draws them any more.
        let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
    }
    let n = fresh.len();
    let (old_icons, old_m) = {
        let mut st = DESK_STATE.borrow_mut();
        let old_icons = std::mem::replace(&mut st.icons, fresh);
        let old_m = st.m.replace(m);
        st.hover = -1;
        if st.focus >= n as i32 {
            st.focus = -1;
        }
        (old_icons, old_m)
    };
    drop(old_icons);
    if let Some(om) = old_m {
        free_metrics(&om);
    }
    desk_icons_layout();
    invalidate_all();
    // A new item from the "New" menu: rename it right away.
    let want = DESK_STATE.borrow_mut().rename_path.take();
    if let Some(p) = want {
        let idx = DESK_STATE.borrow().icons.iter().position(|i| i.path.eq_ignore_ascii_case(&p));
        if let Some(i) = idx {
            select_only(i);
            begin_rename(i);
        }
    }
    log(&format!("desk: {n} desktop icons loaded"));
}

/// Drops the icons and frees everything. Called from shell_mode_stop.
pub fn desk_icons_clear() {
    cancel_rename();
    let (icons, m, id) = {
        let mut st = DESK_STATE.borrow_mut();
        let id = std::mem::take(&mut st.notify_id);
        (std::mem::take(&mut st.icons), st.m.take(), id)
    };
    if id != 0 {
        // SAFETY: the id comes from SHChangeNotifyRegister.
        let _ = unsafe { SHChangeNotifyDeregister(id) };
    }
    let h = desk_hwnd();
    if DROP_TARGET.with(|d| d.borrow_mut().take()).is_some() && !h.0.is_null() {
        // SAFETY: h was registered by ensure_drop_target.
        let _ = unsafe { RevokeDragDrop(h) };
    }
    drop(icons);
    if let Some(m) = m {
        free_metrics(&m);
    }
}

/// The main screen's work area (above AetherRS's bar, because of shell_work_area), in screen coordinates.
fn work_area() -> RECT {
    let mut rc = RECT::default();
    // SAFETY: rc lives during the call.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_err() {
        rc.right = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        rc.bottom = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    }
    rc
}

fn slots_file_path() -> PathBuf {
    crate::log::exe_dir().join("desktop_icons.ini")
}

/// Pure helper: parse `key=col,row` lines into a grid-slot map.
pub fn parse_icon_slots(raw: &str) -> BTreeMap<String, (i32, i32)> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((k, v)) = line.rsplit_once('=') else {
            continue;
        };
        let Some((cs, rs)) = v.split_once(',') else {
            continue;
        };
        if let (Ok(c), Ok(r)) = (cs.trim().parse::<i32>(), rs.trim().parse::<i32>()) {
            let key = k.trim().to_ascii_lowercase();
            if !key.is_empty() && c >= 0 && r >= 0 {
                map.insert(key, (c, r));
            }
        }
    }
    map
}

/// Pure helper: serialize grid slots deterministically (`key=col,row`).
pub fn serialize_icon_slots(slots: &BTreeMap<String, (i32, i32)>) -> String {
    let mut out = String::from("# AetherRS desktop icon grid positions (key=col,row)\r\n");
    for (k, (c, r)) in slots {
        out.push_str(&format!("{k}={c},{r}\r\n"));
    }
    out
}

/// Pure helper: snap `desired` `(col, row)` to the nearest unoccupied cell in the desktop grid.
pub fn find_free_slot(desired: (i32, i32), max_cols: i32, max_rows: i32, occupied: &HashSet<(i32, i32)>) -> (i32, i32) {
    let rows = max_rows.max(1);
    let cols = max_cols.max(1);
    // A place beyond the last column was saved on a larger screen.
    let dc = desired.0.clamp(0, cols - 1);
    let dr = desired.1.clamp(0, rows - 1);
    if !occupied.contains(&(dc, dr)) {
        return (dc, dr);
    }
    let max_rad = cols.max(rows) + 4;
    for rad in 1..=max_rad {
        let mut best: Option<(i32, (i32, i32))> = None;
        for c in (dc - rad).max(0)..=(dc + rad) {
            for r in (dr - rad).max(0)..=(dr + rad).min(rows - 1) {
                if (c - dc).abs().max((r - dr).abs()) != rad {
                    continue;
                }
                if occupied.contains(&(c, r)) {
                    continue;
                }
                let dist = (c - dc).abs() + (r - dr).abs();
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, (c, r)));
                }
            }
        }
        if let Some((_, pos)) = best {
            return pos;
        }
    }
    for c in 0..(cols + 64) {
        for r in 0..rows {
            if !occupied.contains(&(c, r)) {
                return (c, r);
            }
        }
    }
    (dc, dr)
}

fn load_slots_if_needed(st: &mut DeskState) {
    if st.slots_loaded {
        return;
    }
    st.slots_loaded = true;
    if let Ok(raw) = std::fs::read_to_string(slots_file_path()) {
        st.slots = parse_icon_slots(&raw);
    }
}

fn save_slots(slots: &BTreeMap<String, (i32, i32)>) {
    let _ = std::fs::write(slots_file_path(), serialize_icon_slots(slots));
}

fn icon_key(ic: &DeskIcon) -> String {
    if !ic.path.is_empty() {
        ic.path.to_ascii_lowercase()
    } else {
        ic.label.to_ascii_lowercase()
    }
}

/// Grid layout with persistent free-position slots (falls back to column-major auto placement for new icons).
pub fn desk_icons_layout() {
    let wa = work_area();
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let mut st = DESK_STATE.borrow_mut();
    let Some(m) = st.m else { return };
    load_slots_if_needed(&mut st);
    let ox = wa.left - vx + m.margin;
    let oy = wa.top - vy + m.margin;
    let rows = (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1);
    let cols = (((wa.right - wa.left) - 2 * m.margin) / m.cell_w).max(1);

    let mut occupied: HashSet<(i32, i32)> = HashSet::with_capacity(st.icons.len());
    let mut assigned: Vec<Option<(i32, i32)>> = vec![None; st.icons.len()];

    // Pass 1: honor saved positions first.
    for (idx, ic) in st.icons.iter().enumerate() {
        let k = icon_key(ic);
        if let Some(&saved) = st.slots.get(&k) {
            let pos = find_free_slot(saved, all_columns(ox, m.cell_w, cols), rows, &occupied);
            occupied.insert(pos);
            assigned[idx] = Some(pos);
        }
    }

    // A widget on the desktop would hide an icon below it. Icons somebody put there stay there.
    let widgets = widget_places(vx, vy);
    let covered = |c: i32, r: i32| {
        let (l, t) = (ox + c * m.cell_w, oy + r * m.cell_h);
        widgets.iter().any(|w| l < w.right && l + m.cell_w > w.left && t < w.bottom && t + m.cell_h > w.top)
    };
    // Pass 2: place new/unsaved icons in the first free column-major grid slot.
    for idx in 0..st.icons.len() {
        if assigned[idx].is_some() {
            continue;
        }
        let mut chosen = (0, 0);
        'outer: for c in 0..(cols + 64) {
            for r in 0..rows {
                if !occupied.contains(&(c, r)) && !covered(c, r) {
                    chosen = (c, r);
                    break 'outer;
                }
            }
        }
        occupied.insert(chosen);
        assigned[idx] = Some(chosen);
    }

    for (ic, pos) in st.icons.iter_mut().zip(assigned.into_iter()) {
        let (c, r) = pos.unwrap_or((0, 0));
        ic.x = ox + c * m.cell_w;
        ic.y = oy + r * m.cell_h;
    }
}

/// Columns up to the right end of all screens; `cols` = those of the main one.
fn all_columns(left: i32, wide: i32, cols: i32) -> i32 {
    // SAFETY: a plain question to Windows.
    ((unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } - left) / wide.max(1)).max(cols)
}

/// Where the widgets on the desktop are, inside the desktop window.
fn widget_places(vx: i32, vy: i32) -> Vec<RECT> {
    let pills = PILLS.borrow();
    (P_TOP..MAXPILLS)
        .filter(|i| super::core_c2::desk_layer(*i))
        .filter_map(|i| pills.get(i as usize))
        .filter(|p| p.shown && !p.h.0.is_null())
        .map(|p| RECT { left: p.x - vx, top: p.y - vy, right: p.x + p.w - vx, bottom: p.y + p.ht - vy })
        .collect()
}

/// Reset all saved desktop icon positions back to clean alphabetical auto-arrangement.
pub fn desk_icons_auto_arrange() {
    {
        let mut st = DESK_STATE.borrow_mut();
        st.slots.clear();
        st.slots_loaded = true;
    }
    let _ = std::fs::remove_file(slots_file_path());
    desk_icons_layout();
    invalidate_all();
}

fn rows_per_column() -> i32 {
    let wa = work_area();
    let st = DESK_STATE.borrow();
    let Some(m) = st.m else { return 1 };
    (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1)
}

/// The icon's rectangle with the longer text it has when selected (5 lines).
fn icon_bounds(ic: &DeskIcon, m: &Metrics) -> RECT {
    RECT { left: ic.x, top: ic.y, right: ic.x + m.cell_w, bottom: ic.y + m.cell_h + 3 * m.line_h + m.pad }
}

fn invalidate_all() {
    desk_icons_dirty();
}

/// The icons look different now: they are drawn once, after everything that is waiting. See desk_layer.rs.
pub fn desk_icons_dirty() {
    let h = desk_hwnd();
    if !h.0.is_null() && !DIRTY.replace(true) {
        // SAFETY: our own desktop window.
        if unsafe { PostMessageW(Some(h), WM_DESK_LAYER, WPARAM(0), LPARAM(0)) }.is_err() {
            DIRTY.set(false);
        }
    }
}

static DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Desktop window: draw the icons.
const WM_DESK_LAYER: u32 = WM_APP + 0x3D3;

/// The part of the desktop window that icons, names, and the selection frame take.
fn used_area() -> Option<RECT> {
    let st = DESK_STATE.borrow();
    let m = st.m?;
    let icons = st.icons.iter().map(|ic| icon_bounds(ic, &m));
    let r = icons.chain(st.marquee.as_ref().map(|q| norm_rect(q.start, q.cur))).reduce(|a, b| RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })?;
    // SAFETY: plain questions to Windows.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    Some(RECT { left: r.left.max(0), top: r.top.max(0), right: r.right.min(w), bottom: r.bottom.min(h) })
}

fn draw_layer() {
    DIRTY.set(false);
    desk_icons_layout();
    super::desk_layer::icons_show(desk_hwnd(), used_area(), desk_icons_paint);
}

fn invalidate_icon(i: i32) {
    if i >= 0 {
        desk_icons_dirty();
    }
}

fn invalidate_rect(_rc: &RECT) {
    desk_icons_dirty();
}

fn schedule_reload(ms: u32) {
    let h = desk_hwnd();
    if !h.0.is_null() {
        // SAFETY: a timer on our own desktop window.
        unsafe { SetTimer(Some(h), T_DESK_RELOAD, ms, None) };
    }
}

// ---------------------------------------------------------------- drawing

/// Fills a rectangle with the color `rgb` (0xRRGGBB) and alpha `a`, through a 1x1 AlphaBlend.
fn fill_alpha(dc: HDC, rc: &RECT, rgb: u32, a: u8) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let r = ((rgb >> 16) & 0xFF) * a as u32 / 255;
    let g = ((rgb >> 8) & 0xFF) * a as u32 / 255;
    let b = (rgb & 0xFF) * a as u32 / 255;
    // SAFETY: the 1x1 DIB is made, used and freed in this function.
    unsafe {
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = 1;
        bi.bmiHeader.biHeight = 1;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
        if !bits.is_null() {
            *(bits as *mut u32) = (a as u32) << 24 | r << 16 | g << 8 | b;
            let mdc = CreateCompatibleDC(Some(dc));
            let old = SelectObject(mdc, HGDIOBJ(bmp.0));
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            let _ = AlphaBlend(dc, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, mdc, 0, 0, 1, 1, bf);
            SelectObject(mdc, old);
            let _ = DeleteDC(mdc);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
}

/// Highlight box: fill + 1 px border (both transparent).
fn highlight(dc: HDC, rc: &RECT, rgb: u32, fill: u8, edge: u8) {
    fill_alpha(dc, &RECT { left: rc.left + 1, top: rc.top + 1, right: rc.right - 1, bottom: rc.bottom - 1 }, rgb, fill);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.top, right: rc.right, bottom: rc.top + 1 }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.bottom - 1, right: rc.right, bottom: rc.bottom }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.top + 1, right: rc.left + 1, bottom: rc.bottom - 1 }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.right - 1, top: rc.top + 1, right: rc.right, bottom: rc.bottom - 1 }, rgb, edge);
}

/// Draws icons, labels, highlights and the selection box (desk_layer.rs calls it twice: on black and on white).
fn desk_icons_paint(dc: HDC) {
    let st = DESK_STATE.borrow();
    let Some(m) = st.m else { return };
    let renaming = st.rename.as_ref().map(|r| r.pidl);
    let fmt = DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | DT_EDITCONTROL.0);
    // SAFETY: dc is valid, from WM_PAINT; GDI objects are selected and put back.
    unsafe {
        let old_font = SelectObject(dc, HGDIOBJ(m.font.0));
        SetBkMode(dc, TRANSPARENT);
        let mdc = CreateCompatibleDC(Some(dc));
        let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
        for (i, ic) in st.icons.iter().enumerate() {
            let hot = st.hover == i as i32;
            let tx_top = ic.y + m.pad + m.icon_px + m.pad;
            let lines = if ic.selected { 5 } else { 2 };
            let mut buf: Vec<u16> = ic.label.encode_utf16().collect();
            // The real height of the text (limited in lines), for the highlight box.
            let mut calc = RECT { left: ic.x + m.pad, top: tx_top, right: ic.x + m.cell_w - m.pad, bottom: tx_top };
            let _ = DrawTextW(dc, &mut buf.clone(), &mut calc, DRAW_TEXT_FORMAT(fmt.0 | DT_CALCRECT.0));
            let text_h = (calc.bottom - calc.top).clamp(m.line_h, lines * m.line_h);
            if ic.selected || hot {
                let rc = RECT {
                    left: ic.x + 2,
                    top: ic.y + 2,
                    right: ic.x + m.cell_w - 2,
                    bottom: tx_top + text_h + m.pad,
                };
                if ic.selected {
                    highlight(dc, &rc, 0x99C9EF, if hot { 0x80 } else { 0x66 }, 0xB0);
                } else {
                    highlight(dc, &rc, 0xFFFFFF, 0x26, 0x50);
                }
            }
            if !ic.bmp.0.is_null() {
                let ix = ic.x + (m.cell_w - m.icon_px) / 2;
                let old = SelectObject(mdc, HGDIOBJ(ic.bmp.0));
                let _ = AlphaBlend(dc, ix, ic.y + m.pad, m.icon_px, m.icon_px, mdc, 0, 0, m.icon_px, m.icon_px, bf);
                SelectObject(mdc, old);
                if ic.is_link() && !m.link.0.is_null() {
                    let _ = DrawIconEx(dc, ix, ic.y + m.pad, m.link, m.icon_px, m.icon_px, 0, None, DI_NORMAL);
                }
            }
            if renaming == Some(ic.pidl) {
                continue;
            }
            let mut tr = RECT {
                left: ic.x + m.pad,
                top: tx_top,
                right: ic.x + m.cell_w - m.pad,
                bottom: tx_top + lines * m.line_h,
            };
            let mut sh = RECT { left: tr.left + 1, top: tr.top + 1, right: tr.right + 1, bottom: tr.bottom + 1 };
            SetTextColor(dc, COLORREF(0x0000_0000));
            let _ = DrawTextW(dc, &mut buf.clone(), &mut sh, fmt);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            let _ = DrawTextW(dc, &mut buf, &mut tr, fmt);
        }
        let _ = DeleteDC(mdc);
        SelectObject(dc, old_font);
        if let Some(mq) = &st.marquee {
            highlight(dc, &norm_rect(mq.start, mq.cur), 0x3399FF, 0x40, 0xC0);
        }
    }
}

fn norm_rect(a: POINT, b: POINT) -> RECT {
    RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x) + 1, bottom: a.y.max(b.y) + 1 }
}

// ---------------------------------------------------------------- selection

fn hit(x: i32, y: i32) -> Option<usize> {
    let st = DESK_STATE.borrow();
    let m = st.m?;
    st.icons
        .iter()
        .position(|ic| x >= ic.x + 2 && x < ic.x + m.cell_w - 2 && y >= ic.y + 2 && y < ic.y + m.cell_h)
}

/// Uses a new selection and only draws the icons that changed.
fn apply_selection(f: impl Fn(usize, bool) -> bool) {
    let changed: Vec<i32> = {
        let mut st = DESK_STATE.borrow_mut();
        let mut ch = Vec::new();
        for (k, ic) in st.icons.iter_mut().enumerate() {
            let want = f(k, ic.selected);
            if ic.selected != want {
                ic.selected = want;
                ch.push(k as i32);
            }
        }
        ch
    };
    for k in changed {
        invalidate_icon(k);
    }
}

fn set_focus_anchor(i: i32, anchor: bool) {
    let mut st = DESK_STATE.borrow_mut();
    st.focus = i;
    if anchor {
        st.anchor = i;
    }
}

fn select_only(i: usize) {
    apply_selection(|k, _| k == i);
    set_focus_anchor(i as i32, true);
}

fn clear_selection() {
    apply_selection(|_, _| false);
}

fn selected_indices() -> Vec<usize> {
    DESK_STATE.borrow().icons.iter().enumerate().filter(|(_, i)| i.selected).map(|(k, _)| k).collect()
}

/// Copies of pidls (freed on drop): safe across message loops (menu, drag) that can reload the icons.
struct Pidls(Vec<*mut ITEMIDLIST>);

impl Pidls {
    fn arr(&self) -> Vec<*const ITEMIDLIST> {
        self.0.iter().map(|p| *p as *const ITEMIDLIST).collect()
    }
}

impl Drop for Pidls {
    fn drop(&mut self) {
        for p in &self.0 {
            // SAFETY: copies from ILClone that belong to this struct.
            unsafe { ILFree(Some(*p)) };
        }
    }
}

fn selected_pidls() -> Pidls {
    let st = DESK_STATE.borrow();
    Pidls(
        st.icons
            .iter()
            .filter(|i| i.selected && !i.pidl.is_null())
            // SAFETY: the icon's pidl is valid during the borrow; Pidls owns the copy.
            .map(|i| unsafe { ILClone(i.pidl) })
            .filter(|p| !p.is_null())
            .collect(),
    )
}

// ---------------------------------------------------------------- menu shell

/// desk_proc passes WM_INITMENUPOPUP/DRAWITEM/MEASUREITEM/MENUCHAR here while a shell menu is open.
fn menu_msg(m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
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
    let id = track_menu_ex(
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

fn invoke_verb(cm: &IContextMenu, verb: &str) -> bool {
    let a: Vec<u8> = verb.bytes().chain(std::iter::once(0)).collect();
    let w = to_wide_z(verb);
    let mut ici: CMINVOKECOMMANDINFOEX = unsafe { zeroed() };
    ici.cbSize = size_of::<CMINVOKECOMMANDINFOEX>() as u32;
    ici.fMask = CMIC_MASK_UNICODE | key_mods();
    ici.hwnd = desk_hwnd();
    ici.lpVerb = PCSTR(a.as_ptr());
    ici.lpVerbW = pcw(&w);
    ici.nShow = SW_SHOWNORMAL.0;
    // SAFETY: a and w live during the call.
    unsafe { cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) }.is_ok()
}

fn command_verb(cm: &IContextMenu, id: usize) -> String {
    let mut buf = [0u16; 80];
    // SAFETY: a buffer of 80 wide characters; GCS_VERBW writes a wide string.
    let ok = unsafe { cm.GetCommandString(id, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), 80) }.is_ok();
    if !ok {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n]).to_lowercase()
}

fn selection_menu(sf: &IShellFolder, pidls: &Pidls) -> Option<IContextMenu> {
    // SAFETY: a child pidl of the Desktop that lives during the call.
    unsafe { sf.GetUIObjectOf::<IContextMenu>(desk_hwnd(), &pidls.arr(), None) }.ok()
}

/// Runs a verb on the selection (delete, copy, cut, properties) without showing a menu.
fn verb_on_selection(verb: &str) {
    let pidls = selected_pidls();
    if pidls.0.is_empty() {
        return;
    }
    let Some(sf) = desktop_folder() else { return };
    let Some(cm) = selection_menu(&sf, &pidls) else { return };
    // SAFETY: a temporary menu for QueryContextMenu (some handlers need it before InvokeCommand).
    unsafe {
        if let Ok(hm) = CreatePopupMenu() {
            let _ = cm.QueryContextMenu(hm, 0, CM_FIRST, CM_LAST, CMF_NORMAL);
            let ok = invoke_verb(&cm, verb);
            let _ = DestroyMenu(hm);
            if !ok {
                log(&format!("desk: verb {verb} failed"));
            }
        }
    }
}

/// The right-click menu of the selected icons: the original shell menu. "Rename" and "Open" for folders are handled
/// here.
fn item_menu(pt: POINT, extended: bool) {
    let pidls = selected_pidls();
    if pidls.0.is_empty() {
        return;
    }
    let Some(sf) = desktop_folder() else { return };
    let Some(cm) = selection_menu(&sf, &pidls) else { return };
    let Ok(hm) = (unsafe { CreatePopupMenu() }) else { return };
    let flags = CMF_NORMAL | CMF_CANRENAME | if extended { CMF_EXTENDEDVERBS } else { 0 };
    // SAFETY: hm is a new menu; ids CM_FIRST..CM_LAST.
    if unsafe { cm.QueryContextMenu(hm, 0, CM_FIRST, CM_LAST, flags) }.is_err() {
        let _ = unsafe { DestroyMenu(hm) };
        return;
    }
    let cmd = track_shell_menu(hm, pt, Some(cm.clone()));
    let _ = unsafe { DestroyMenu(hm) };
    if cmd < CM_FIRST as i32 || cmd > CM_LAST as i32 {
        return;
    }
    let id = (cmd as u32 - CM_FIRST) as usize;
    let verb = command_verb(&cm, id);
    let sel = selected_indices();
    match verb.as_str() {
        "rename" => {
            let f = DESK_STATE.borrow().focus;
            let i = if f >= 0 && sel.contains(&(f as usize)) { Some(f as usize) } else { sel.first().copied() };
            if let Some(i) = i {
                begin_rename(i);
            }
        }
        // Folders open in aetherfiles (there is no Explorer in shell mode).
        "open" | "explore" | "opennewwindow" if sel.len() == 1 && DESK_STATE.borrow().icons[sel[0]].is_folder() => {
            open_icon(sel[0]);
        }
        "open" if sel.len() == 1 && SHELL_MODE.get() && !DESK_STATE.borrow().icons[sel[0]].is_folder() => {
            open_icon(sel[0]);
        }
        "openas" if sel.len() == 1 && !DESK_STATE.borrow().icons[sel[0]].is_folder() => {
            let p = DESK_STATE.borrow().icons[sel[0]].path.clone();
            let exe = format!("{}\\aetherfiles.exe", DIR.borrow());
            if !p.is_empty()
                && std::path::Path::new(&exe).is_file()
                && std::process::Command::new(&exe).args(["--openwith-pick", &p]).spawn().is_ok()
            {
                return;
            }
            if !invoke_id(&cm, id, Some(pt)) {
                log(&format!("desk: menu command {id} ({verb}) failed"));
            }
        }
        _ => {
            if !invoke_id(&cm, id, Some(pt)) {
                log(&format!("desk: menu command {id} ({verb}) failed"));
            }
        }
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

fn can_paste() -> bool {
    // SAFETY: no pointers.
    unsafe {
        let idl = RegisterClipboardFormatW(w!("Shell IDList Array"));
        IsClipboardFormatAvailable(CF_HDROP).is_ok() || (idl != 0 && IsClipboardFormatAvailable(idl).is_ok())
    }
}

fn paste(verb: &str) {
    let Some(cm) = desktop_item_ui::<IContextMenu>() else { return };
    // SAFETY: a temporary menu for QueryContextMenu.
    unsafe {
        if let Ok(hm) = CreatePopupMenu() {
            let _ = cm.QueryContextMenu(hm, 0, CM_FIRST, CM_LAST, CMF_NORMAL);
            if !invoke_verb(&cm, verb) {
                log(&format!("desk: {verb} failed"));
            }
            let _ = DestroyMenu(hm);
        }
    }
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

const ID_VIEW_LARGE: i32 = 60;
const ID_VIEW_MEDIUM: i32 = 61;
const ID_VIEW_SMALL: i32 = 62;
const ID_VIEW_SHOW: i32 = 63;
const ID_VIEW_AUTOARRANGE: i32 = 64;
const ID_PASTE: i32 = 65;
const ID_PASTE_LINK: i32 = 66;
const ID_SORT_NAME: i32 = 67;
const ID_SORT_SIZE: i32 = 68;
const ID_SORT_TYPE: i32 = 69;
const ID_SORT_DATE: i32 = 70;
const ID_OPEN_TERMINAL: i32 = 71;
const ID_EDIT_WIDGETS: i32 = 72;
const ID_PERSONALIZE_AETHER: i32 = 73;

#[derive(Clone, Copy)]
enum DeskSortKey {
    Name,
    Size,
    ItemType,
    DateModified,
}

fn desk_icons_sort_by(key: DeskSortKey) {
    let slots_copy = {
        let mut st = DESK_STATE.borrow_mut();
        st.icons.sort_by(|a, b| {
            // Keep folders grouped first (Windows Explorer convention) for Name/Type.
            let af = a.is_folder();
            let bf = b.is_folder();
            match key {
                DeskSortKey::Name => bf
                    .cmp(&af)
                    .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase())),
                DeskSortKey::ItemType => {
                    let ext = |p: &str| {
                        std::path::Path::new(p)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase()
                    };
                    bf.cmp(&af)
                        .then_with(|| ext(&a.path).cmp(&ext(&b.path)))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
                DeskSortKey::Size => {
                    let sz = |p: &str| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    sz(&b.path)
                        .cmp(&sz(&a.path))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
                DeskSortKey::DateModified => {
                    let mt = |p: &str| {
                        std::fs::metadata(p)
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                    };
                    mt(&b.path)
                        .cmp(&mt(&a.path))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
            }
        });
        st.slots.clear();
        if let Some(m) = st.m {
            let wa = work_area();
            let rows = (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1);
            let keys: Vec<String> = st.icons.iter().map(icon_key).collect();
            for (idx, k) in keys.into_iter().enumerate() {
                let c = (idx as i32) / rows;
                let r = (idx as i32) % rows;
                st.slots.insert(k, (c, r));
            }
        }
        st.slots.clone()
    };
    save_slots(&slots_copy);
    desk_icons_layout();
    invalidate_all();
}

fn open_desktop_terminal() {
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
    let _ = crate::terminal_shell::open_external(None, &dir_arg, false);
}

/// Public helpers consumed by `desk_menu_ui` (Windows 11 Fluent Desktop Context Menu).
pub fn desk_current_icon_size() -> i32 {
    desk_icon_size()
}

pub fn desk_current_icons_hidden() -> bool {
    desk_icons_hidden()
}

pub fn desk_can_paste() -> bool {
    can_paste()
}

pub fn desk_set_size_public(sz: i32) {
    desk_set_icon_size(sz);
}

pub fn desk_toggle_hidden_public() {
    desk_icons_set_hidden(!desk_icons_hidden());
}

static DESK_LAST_SORT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

pub fn desk_current_sort_public() -> i32 {
    DESK_LAST_SORT.get()
}

pub fn desk_sort_public(kind: i32) {
    DESK_LAST_SORT.set(kind);
    match kind {
        1 => desk_icons_sort_by(DeskSortKey::Size),
        2 => desk_icons_sort_by(DeskSortKey::ItemType),
        3 => desk_icons_sort_by(DeskSortKey::DateModified),
        _ => desk_icons_sort_by(DeskSortKey::Name),
    }
}

pub fn desk_do_paste_public(shortcut: bool) {
    paste(if shortcut { "pastelink" } else { "paste" });
}

pub fn desk_open_terminal_public() {
    open_desktop_terminal();
}

fn user_desktop_dir() -> String {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            })
            .unwrap_or_default()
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
        DESK_STATE.borrow_mut().rename_path = Some(path.to_string_lossy().into_owned());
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

/// Fallback: open the native Windows shell `NewMenu` popup for third-party file templates.
pub fn desk_open_classic_new_menu(pt: POINT) {
    let Some(cm) = new_menu() else { return };
    let Ok(hm) = (unsafe { CreatePopupMenu() }) else { return };
    let added = unsafe { cm.QueryContextMenu(hm, 0, NEW_FIRST, NEW_LAST, CMF_NORMAL).is_ok() };
    if added {
        let c = track_shell_menu(hm, pt, Some(cm.clone()));
        let _ = unsafe { DestroyMenu(hm) };
        if c >= NEW_FIRST as i32 && c <= NEW_LAST as i32 {
            DESK_STATE.borrow_mut().pending_new = Some(Instant::now());
            let _ = invoke_id(&cm, (c as u32 - NEW_FIRST) as usize, Some(pt));
        }
    } else {
        let _ = unsafe { DestroyMenu(hm) };
    }
}

/// Desktop background context menu: opens our Windows 11-style Direct2D/Mica Fluent Context Menu.
pub fn desk_background_menu(pt: POINT) {
    super::desk_menu_ui::desk_menu_open(pt);
}

#[allow(dead_code)]
fn _legacy_desk_background_menu(pt: POINT) {
    sync_popup_menu_theme(!LIGHT.get());
    let Ok(hm) = (unsafe { CreatePopupMenu() }) else { return };
    let size = desk_icon_size();
    let hidden = desk_icons_hidden();
    let editing_widgets = super::widgets::wg_is_edit_mode();
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
    let mut temp_bmps: Vec<HBITMAP> = Vec::with_capacity(14);
    let mut attach_icon = |menu: HMENU, pos_or_id: u32, by_pos: bool, gl: u16, accent: bool| {
        let hb = if accent {
            glyph_bitmap_colored(gl, PALETTE.borrow().accent)
        } else {
            glyph_bitmap(gl)
        };
        if !hb.0.is_null() {
            set_item_bitmap(menu, pos_or_id, by_pos, hb);
            temp_bmps.push(hb);
        }
    };

    // SAFETY: all menus are valid; the submenu belongs to hm and goes with DestroyMenu(hm).
    unsafe {
        // 1. View >
        if let Ok(view) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(view, chk(size == 96), ID_VIEW_LARGE as usize, w!("Large icons"));
            let _ = crate::lang::AppendMenuW(view, chk(size == 48), ID_VIEW_MEDIUM as usize, w!("Medium icons"));
            let _ = crate::lang::AppendMenuW(view, chk(size == 32), ID_VIEW_SMALL as usize, w!("Small icons"));
            let _ = crate::lang::AppendMenuW(view, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(view, MF_STRING, ID_VIEW_AUTOARRANGE as usize, w!("Auto arrange icons"));
            let _ = crate::lang::AppendMenuW(view, chk(!hidden), ID_VIEW_SHOW as usize, w!("Show desktop icons"));
            let pos = GetMenuItemCount(Some(hm)).max(0) as u32;
            let _ = crate::lang::AppendMenuW(hm, MF_POPUP, view.0 as usize, w!("View"));
            attach_icon(hm, pos, true, 0xE80A, false); // GridView
        }
        // 2. Sort by >
        if let Ok(sort) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(sort, MF_STRING, ID_SORT_NAME as usize, w!("Name"));
            let _ = crate::lang::AppendMenuW(sort, MF_STRING, ID_SORT_SIZE as usize, w!("Size"));
            let _ = crate::lang::AppendMenuW(sort, MF_STRING, ID_SORT_TYPE as usize, w!("Item type"));
            let _ = crate::lang::AppendMenuW(sort, MF_STRING, ID_SORT_DATE as usize, w!("Date modified"));
            let pos = GetMenuItemCount(Some(hm)).max(0) as u32;
            let _ = crate::lang::AppendMenuW(hm, MF_POPUP, sort.0 as usize, w!("Sort by"));
            attach_icon(hm, pos, true, 0xE8CB, false); // Sort
        }
        // 3. Refresh
        let _ = crate::lang::AppendMenuW(hm, MF_STRING, 4, w!("Refresh"));
        attach_icon(hm, 4, false, 0xE72C, false); // Refresh

        let _ = crate::lang::AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());

        // 4. Paste / Paste shortcut
        let pf = if can_paste() { MF_STRING } else { MF_STRING | MF_GRAYED };
        let _ = crate::lang::AppendMenuW(hm, pf, ID_PASTE as usize, w!("Paste\tCtrl+V"));
        attach_icon(hm, ID_PASTE as u32, false, 0xE77F, false); // Paste
        if can_paste() {
            let _ = crate::lang::AppendMenuW(hm, pf, ID_PASTE_LINK as usize, w!("Paste shortcut"));
            attach_icon(hm, ID_PASTE_LINK as u32, false, 0xE71B, false); // Link
        }
    }

    // 5. Native Windows "New >" submenu (Folder, Shortcut, Text Document, etc.)
    let nm = new_menu();
    if let Some(cm) = &nm {
        unsafe {
            let pos = GetMenuItemCount(Some(hm)).max(0) as u32;
            if cm.QueryContextMenu(hm, pos, NEW_FIRST, NEW_LAST, CMF_NORMAL).is_ok() {
                attach_icon(hm, pos, true, 0xE710, false); // Add / New
            }
        }
    }

    unsafe {
        let _ = crate::lang::AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());

        // 6. Desktop widgets Edit Mode + submenu
        let edit_lbl = if editing_widgets {
            w!("Done editing")
        } else {
            w!("Edit")
        };
        let _ = crate::lang::AppendMenuW(hm, chk(editing_widgets), ID_EDIT_WIDGETS as usize, edit_lbl);
        attach_icon(hm, ID_EDIT_WIDGETS as u32, false, 0xE70F, editing_widgets); // Edit

        let wg_pos = GetMenuItemCount(Some(hm)).max(0) as u32;
        super::widgets::wg_append_desktop_menu(hm);
        attach_icon(hm, wg_pos, true, 0xF246, false); // Widgets / ViewDashboard

        // 7. Open in Terminal
        let _ = crate::lang::AppendMenuW(hm, MF_STRING, ID_OPEN_TERMINAL as usize, w!("Open in Terminal"));
        attach_icon(hm, ID_OPEN_TERMINAL as u32, false, 0xE756, false); // CommandPrompt

        let _ = crate::lang::AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());

        // 8. Display settings & Personalize
        let _ = crate::lang::AppendMenuW(hm, MF_STRING, 2, w!("Display settings"));
        attach_icon(hm, 2, false, 0xE7F4, false); // TVMonitor
        let _ = crate::lang::AppendMenuW(hm, MF_STRING, ID_PERSONALIZE_AETHER as usize, w!("Personalize"));
        attach_icon(hm, ID_PERSONALIZE_AETHER as u32, false, 0xE771, false); // Personalize / Brush

        let _ = crate::lang::AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());

        // 9. Show more options > (Wallpaper, Empty Recycle Bin, Windows Personalization, AetherRS menu)
        if let Ok(more) = CreatePopupMenu() {
            desk_wall_menu_add(more);
            let _ = crate::lang::AppendMenuW(more, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(more, MF_STRING, 5, w!("Empty Recycle Bin"));
            let _ = crate::lang::AppendMenuW(more, MF_STRING, 1, w!("Windows Personalization"));
            let _ = crate::lang::AppendMenuW(more, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(more, MF_STRING, 3, w!("AetherRS taskbar menu"));
            let pos = GetMenuItemCount(Some(hm)).max(0) as u32;
            let _ = crate::lang::AppendMenuW(hm, MF_POPUP, more.0 as usize, w!("Show more options"));
            attach_icon(hm, pos, true, 0xE712, false); // More
        }
    }

    let c = track_shell_menu(hm, pt, nm.clone());
    let _ = unsafe { DestroyMenu(hm) };
    for hb in temp_bmps {
        let _ = unsafe { DeleteObject(HGDIOBJ(hb.0)) };
    }

    if c >= NEW_FIRST as i32 && c <= NEW_LAST as i32 {
        if let Some(cm) = &nm {
            DESK_STATE.borrow_mut().pending_new = Some(Instant::now());
            if !invoke_id(cm, (c as u32 - NEW_FIRST) as usize, Some(pt)) {
                log("desk: the new item could not be created");
            }
        }
        return;
    }
    if desk_wall_cmd(c) {
        return;
    }
    if super::widgets::wg_handle_desktop_cmd(c) {
        return;
    }
    match c {
        ID_VIEW_LARGE => desk_set_icon_size(96),
        ID_VIEW_MEDIUM => desk_set_icon_size(48),
        ID_VIEW_SMALL => desk_set_icon_size(32),
        ID_VIEW_AUTOARRANGE => desk_icons_auto_arrange(),
        ID_VIEW_SHOW => desk_icons_set_hidden(!hidden),
        ID_SORT_NAME => desk_icons_sort_by(DeskSortKey::Name),
        ID_SORT_SIZE => desk_icons_sort_by(DeskSortKey::Size),
        ID_SORT_TYPE => desk_icons_sort_by(DeskSortKey::ItemType),
        ID_SORT_DATE => desk_icons_sort_by(DeskSortKey::DateModified),
        ID_PASTE => paste("paste"),
        ID_PASTE_LINK => paste("pastelink"),
        ID_OPEN_TERMINAL => open_desktop_terminal(),
        ID_EDIT_WIDGETS => super::widgets::wg_toggle_edit_mode(),
        ID_PERSONALIZE_AETHER => open_aether_settings(Some("--page=appearance")),
        1 => shell_open("ms-settings:personalization"),
        2 => shell_open("ms-settings:display"),
        3 => main_menu(MSG.get(), pt, false),
        4 => desk_icons_reload(),
        5 => desk_recycle_empty(),
        _ => {}
    }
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

// ---------------------------------------------------------------- open

fn open_icon(i: usize) {
    let (path, folder) = {
        let st = DESK_STATE.borrow();
        let Some(ic) = st.icons.get(i) else { return };
        (ic.path.clone(), ic.is_folder())
    };
    if folder {
        // Folders (also virtual ones: This PC, Recycle Bin) are opened by aetherfiles, without Explorer.
        let p = match path.strip_prefix("::") {
            Some(rest) => format!("shell:::{rest}"),
            None => path,
        };
        open_folder_window(&p);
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
        let single = {
            let st = DESK_STATE.borrow();
            // SAFETY: Pidls owns the copy.
            Pidls(vec![unsafe { ILClone(st.icons[i].pidl) }])
        };
        let Some(sf) = desktop_folder() else { return };
        let Some(cm) = selection_menu(&sf, &single) else { return };
        // SAFETY: a temporary menu.
        unsafe {
            if let Ok(hm) = CreatePopupMenu() {
                if cm.QueryContextMenu(hm, 0, CM_FIRST, CM_LAST, CMF_DEFAULTONLY).is_ok() {
                    let def = GetMenuDefaultItem(hm, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0));
                    if def != u32::MAX && def >= CM_FIRST {
                        invoke_id(&cm, (def - CM_FIRST) as usize, None);
                    }
                }
                let _ = DestroyMenu(hm);
            }
        }
    }
}

// ---------------------------------------------------------------- rename

/// Message to the desktop window: renaming is done (wParam 1 = save).
pub const WM_DESK_RENAME_END: u32 = WM_APP + 0x3D2;

fn begin_rename(i: usize) {
    if DESK_STATE.borrow().rename.is_some() {
        return;
    }
    let h = desk_hwnd();
    let Some(sf) = desktop_folder() else { return };
    let (pidl, text, rc, font, folder) = {
        let st = DESK_STATE.borrow();
        let (Some(m), Some(ic)) = (st.m, st.icons.get(i)) else { return };
        // SAFETY: the icon's pidl is valid; Rename owns the copy.
        let pidl = unsafe { ILClone(ic.pidl) };
        let text = display_name(&sf, ic.pidl, SHGDN_INFOLDER | SHGDN_FOREDITING);
        let top = ic.y + m.pad + m.icon_px + m.pad;
        let rc = RECT { left: ic.x + 1, top, right: ic.x + m.cell_w - 1, bottom: top + 3 * m.line_h + 6 };
        (pidl, text, rc, m.font, ic.is_folder())
    };
    if pidl.is_null() || text.is_empty() {
        unsafe { ILFree(Some(pidl)) };
        return;
    }
    let wt = to_wide_z(&text);
    // ES_CENTER | ES_MULTILINE | ES_AUTOVSCROLL
    // A window of its own: the desktop window shows no child windows (see desk_layer.rs).
    let style = WS_POPUP | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(0x1 | 0x4 | 0x40);
    let mut at = RECT::default();
    // SAFETY: `at` lives for the call.
    let _ = unsafe { GetWindowRect(h, &mut at) };
    let rc = RECT { left: rc.left + at.left, top: rc.top + at.top, right: rc.right + at.left, bottom: rc.bottom + at.top };
    // SAFETY: the edit window belongs to the desktop window; end_rename destroys it.
    let edit = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("EDIT"),
            pcw(&wt),
            style,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            Some(h),
            None,
            Some(HI.get()),
            None,
        )
    };
    let Ok(edit) = edit else {
        unsafe { ILFree(Some(pidl)) };
        return;
    };
    // Select the name without its extension, like Explorer.
    let stem = if folder { None } else { text.rfind('.').filter(|&p| p > 0) };
    let end = stem.map(|p| text[..p].encode_utf16().count() as isize).unwrap_or(-1);
    // SAFETY: the edit is valid; its subclass is removed on WM_NCDESTROY.
    unsafe {
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(edit, 0x00B1, Some(WPARAM(0)), Some(LPARAM(end))); // EM_SETSEL
        let _ = SetWindowSubclass(edit, Some(rename_proc), 1, 0);
        let _ = SetFocus(Some(edit));
    }
    DESK_STATE.borrow_mut().rename = Some(Rename { edit, pidl, original: text });
    invalidate_icon(i as i32);
}

unsafe extern "system" fn rename_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let desk = desk_hwnd();
    match m {
        WM_GETDLGCODE => return LRESULT(0x4), // DLGC_WANTALLKEYS
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize || wp.0 == VK_ESCAPE.0 as usize => {
            let save = wp.0 == VK_RETURN.0 as usize;
            let _ = unsafe { PostMessageW(Some(desk), WM_DESK_RENAME_END, WPARAM(save as usize), LPARAM(0)) };
            return LRESULT(0);
        }
        WM_CHAR if matches!(wp.0, 0x0D | 0x0A | 0x1B) => return LRESULT(0),
        WM_KILLFOCUS => {
            let _ = unsafe { PostMessageW(Some(desk), WM_DESK_RENAME_END, WPARAM(1), LPARAM(0)) };
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(h, Some(rename_proc), 1) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

fn end_rename(save: bool) {
    let Some(r) = DESK_STATE.borrow_mut().rename.take() else { return };
    if save {
        // SAFETY: the edit is still alive (destroyed below).
        let text = unsafe {
            let n = GetWindowTextLengthW(r.edit).max(0) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = GetWindowTextW(r.edit, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..got])
        };
        let text = text.trim().to_string();
        if !text.is_empty() && text != r.original {
            if let Some(sf) = desktop_folder() {
                let wt = to_wide_z(&text);
                // SAFETY: Rename owns the pidl; the name ends with a NUL.
                let res = unsafe {
                    sf.SetNameOf(Some(desk_hwnd()), r.pidl, pcw(&wt), SHGDNF(SHGDN_INFOLDER | SHGDN_FOREDITING), None)
                };
                if res.is_err() {
                    log("desk: rename failed");
                }
            }
        }
    }
    // SAFETY: edit and pidl belong to Rename.
    unsafe {
        let _ = DestroyWindow(r.edit);
        ILFree(Some(r.pidl));
        let _ = SetFocus(Some(desk_hwnd()));
    }
    invalidate_all();
    schedule_reload(150);
}

fn cancel_rename() {
    end_rename(false);
}

// ---------------------------------------------------------------- shell messages

fn ensure_notify() {
    let h = desk_hwnd();
    if h.0.is_null() || DESK_STATE.borrow().notify_id != 0 {
        return;
    }
    let mut entries: Vec<SHChangeNotifyEntry> = Vec::new();
    // SAFETY: these pidls stay alive as long as the process (SHChangeNotifyRegister refers to them); there are only
    // three.
    unsafe {
        for id in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
            if let Ok(p) = SHGetKnownFolderIDList(id, 0, None) {
                entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: false.into() });
            }
        }
        let w = to_wide_z(&format!("::{RECYCLE_CLSID}"));
        let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(pcw(&w), None, &mut p, 0, None).is_ok() && !p.is_null() {
            entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: false.into() });
        }
        if entries.is_empty() {
            return;
        }
        // SHCNRF_InterruptLevel | SHCNRF_ShellLevel: changes made by any process are reported.
        let id = SHChangeNotifyRegister(h, SHCNRF_SOURCE(0x1 | 0x2), SHCNE_ALLEVENTS, WM_DESK_NOTIFY, entries.len() as i32, entries.as_ptr());
        if id == 0 {
            log("desk: SHChangeNotifyRegister failed; the desktop updates with Refresh (F5) only");
        }
        DESK_STATE.borrow_mut().notify_id = id;
    }
}

fn on_notify(wp: WPARAM, lp: LPARAM) {
    let event = lp.0 as i32;
    let recent = DESK_STATE.borrow().pending_new.is_some_and(|t| t.elapsed().as_secs() < 8);
    if recent && event & (SHCNE_CREATE | SHCNE_MKDIR) != 0 && wp.0 != 0 {
        // Without SHCNRF_NewDelivery: wParam points to two absolute pidls, valid during this message.
        let first = unsafe { *(wp.0 as *const *const ITEMIDLIST) };
        if !first.is_null() {
            let mut buf = [0u16; 260];
            // SAFETY: first is valid during the message; buf has 260 characters.
            if unsafe { SHGetPathFromIDListW(first, &mut buf) }.as_bool() {
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let mut st = DESK_STATE.borrow_mut();
                st.rename_path = Some(String::from_utf16_lossy(&buf[..n]));
                st.pending_new = None;
            }
        }
    }
    schedule_reload(250);
}

// ---------------------------------------------------------------- drag and drop

fn ensure_ole() -> bool {
    if let Some(v) = DESK_STATE.borrow().ole_ok {
        return v;
    }
    // SAFETY: the main thread is an STA (RoInitialize); OleInitialize adds a reference that is never released.
    let ok = unsafe { OleInitialize(None) }.is_ok();
    if !ok {
        log("desk: OleInitialize failed; drag and drop on the desktop is off");
    }
    DESK_STATE.borrow_mut().ole_ok = Some(ok);
    ok
}

fn start_drag(start_pt: POINT) {
    let pidls = selected_pidls();
    if pidls.0.is_empty() || !ensure_ole() {
        return;
    }
    // Snapshot selected icons' current grid cells so dropping on the desktop background repositions them cleanly.
    let wa = work_area();
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    {
        let mut st = DESK_STATE.borrow_mut();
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
        DESK_STATE.borrow_mut().internal_drag = None;
        return;
    };
    // SAFETY: the copied pidls live during the call.
    let Ok(data) = (unsafe { sf.GetUIObjectOf::<IDataObject>(desk_hwnd(), &pidls.arr(), None) }) else {
        DESK_STATE.borrow_mut().internal_drag = None;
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
    DESK_STATE.borrow_mut().internal_drag = None;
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
            let st = DESK_STATE.borrow();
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
        let mut st = DESK_STATE.borrow_mut();
        std::mem::replace(&mut st.hover, idx)
    };
    if old != idx {
        invalidate_icon(old);
        invalidate_icon(idx);
    }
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
        let is_internal_bg = idx < 0 && DESK_STATE.borrow().internal_drag.is_some();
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
            let dragged = DESK_STATE.borrow_mut().internal_drag.take();
            if let Some((start_pt, items)) = dragged {
                let dp = client_pt(pt);
                let wa = work_area();
                let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
                let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
                let slots_copy = {
                    let mut st = DESK_STATE.borrow_mut();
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

fn ensure_drop_target() {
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

// ---------------------------------------------------------------- messages of the desktop window

fn lparam_pt(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 }
}

fn to_screen(p: POINT) -> POINT {
    let mut s = p;
    let _ = unsafe { ClientToScreen(desk_hwnd(), &mut s) };
    s
}

fn icon_center(i: usize) -> POINT {
    let st = DESK_STATE.borrow();
    match (st.m, st.icons.get(i)) {
        (Some(m), Some(ic)) => POINT { x: ic.x + m.cell_w / 2, y: ic.y + m.cell_h / 2 },
        _ => POINT { x: 0, y: 0 },
    }
}

fn on_lbutton_down(p: POINT, mods: u32) {
    let h = desk_hwnd();
    if DESK_STATE.borrow().rename.is_some() {
        end_rename(true);
    }
    // SAFETY: our own window.
    unsafe {
        let _ = SetFocus(Some(h));
    }
    let ctrl = mods & 0x8 != 0;
    let shift = mods & 0x4 != 0;
    if let Some(i) = hit(p.x, p.y) {
        if ctrl {
            apply_selection(|k, s| if k == i { !s } else { s });
            set_focus_anchor(i as i32, true);
        } else if shift {
            let a = DESK_STATE.borrow().anchor;
            let a = if a < 0 { i } else { a as usize };
            let (lo, hi) = (a.min(i), a.max(i));
            apply_selection(|k, _| k >= lo && k <= hi);
            set_focus_anchor(i as i32, false);
        } else if !DESK_STATE.borrow().icons[i].selected {
            select_only(i);
        } else {
            set_focus_anchor(i as i32, true);
        }
        DESK_STATE.borrow_mut().press = Some(Press { pt: p, idx: i, mods });
    } else {
        if !ctrl {
            clear_selection();
        }
        let base: Vec<bool> = DESK_STATE.borrow().icons.iter().map(|i| i.selected).collect();
        DESK_STATE.borrow_mut().marquee = Some(Marquee { start: p, cur: p, base });
    }
    unsafe { SetCapture(h) };
}

fn on_mouse_move(p: POINT, mods: u32) {
    let h = desk_hwnd();
    // Drag threshold of an icon.
    let drag = {
        let st = DESK_STATE.borrow();
        st.press.as_ref().map(|pr| {
            let cx = unsafe { GetSystemMetrics(SM_CXDRAG) };
            let cy = unsafe { GetSystemMetrics(SM_CYDRAG) };
            (p.x - pr.pt.x).abs() > cx || (p.y - pr.pt.y).abs() > cy
        })
    };
    if let Some(moved) = drag {
        if moved {
            let start_pt = DESK_STATE.borrow_mut().press.take().map_or(p, |pr| pr.pt);
            let _ = unsafe { ReleaseCapture() };
            start_drag(start_pt);
        }
        return;
    }
    let mq = {
        let mut st = DESK_STATE.borrow_mut();
        st.marquee.as_mut().map(|mq| {
            let old = norm_rect(mq.start, mq.cur);
            mq.cur = p;
            (old, norm_rect(mq.start, mq.cur), mq.base.clone())
        })
    };
    if let Some((old, new, base)) = mq {
        let ctrl = mods & 0x8 != 0;
        let cells: Vec<RECT> = {
            let st = DESK_STATE.borrow();
            let m = st.m;
            st.icons
                .iter()
                .map(|ic| match m {
                    Some(m) => RECT { left: ic.x + 2, top: ic.y + 2, right: ic.x + m.cell_w - 2, bottom: ic.y + m.cell_h },
                    None => RECT::default(),
                })
                .collect()
        };
        let inter = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        apply_selection(|k, _| {
            let hitk = inter(&cells[k], &new);
            let b = base.get(k).copied().unwrap_or(false);
            if ctrl { b ^ hitk } else { b || hitk }
        });
        let u = RECT {
            left: old.left.min(new.left) - 1,
            top: old.top.min(new.top) - 1,
            right: old.right.max(new.right) + 1,
            bottom: old.bottom.max(new.bottom) + 1,
        };
        invalidate_rect(&u);
        return;
    }
    let new = hit(p.x, p.y).map_or(-1, |i| i as i32);
    let (old, track) = {
        let mut st = DESK_STATE.borrow_mut();
        let old = std::mem::replace(&mut st.hover, new);
        let track = !st.tracking_leave;
        st.tracking_leave = true;
        (old, track)
    };
    if old != new {
        invalidate_icon(old);
        invalidate_icon(new);
    }
    if track {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut tme) };
    }
}

fn on_lbutton_up() {
    let (press, mq) = {
        let mut st = DESK_STATE.borrow_mut();
        (st.press.take(), st.marquee.take())
    };
    if let Some(pr) = press {
        if pr.mods & (0x8 | 0x4) == 0 {
            select_only(pr.idx);
        }
    }
    if let Some(mq) = mq {
        let r = norm_rect(mq.start, mq.cur);
        invalidate_rect(&RECT { left: r.left - 1, top: r.top - 1, right: r.right + 1, bottom: r.bottom + 1 });
    }
    let _ = unsafe { ReleaseCapture() };
}

fn move_focus(dx: i32, dy: i32) {
    let n = DESK_STATE.borrow().icons.len() as i32;
    if n == 0 {
        return;
    }
    let rows = rows_per_column();
    let f = DESK_STATE.borrow().focus;
    let next = if f < 0 { 0 } else { (f + dy + dx * rows).clamp(0, n - 1) };
    select_only(next as usize);
}

fn on_key(vk: u32) -> bool {
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    match vk {
        v if v == VK_F5.0 as u32 => desk_icons_reload(),
        v if v == VK_F2.0 as u32 => {
            let f = DESK_STATE.borrow().focus;
            let sel = selected_indices();
            let i = if f >= 0 && sel.contains(&(f as usize)) { Some(f as usize) } else { sel.first().copied() };
            if let Some(i) = i {
                begin_rename(i);
            }
        }
        v if v == VK_RETURN.0 as u32 => {
            for i in selected_indices().into_iter().take(15) {
                open_icon(i);
            }
        }
        v if v == VK_DELETE.0 as u32 => verb_on_selection("delete"),
        v if v == VK_UP.0 as u32 => move_focus(0, -1),
        v if v == VK_DOWN.0 as u32 => move_focus(0, 1),
        v if v == VK_LEFT.0 as u32 => move_focus(-1, 0),
        v if v == VK_RIGHT.0 as u32 => move_focus(1, 0),
        0x41 if ctrl => apply_selection(|_, _| true),
        0x43 if ctrl => verb_on_selection("copy"),
        0x58 if ctrl => verb_on_selection("cut"),
        0x56 if ctrl => paste("paste"),
        _ => return false,
    }
    true
}

/// The desktop window's messages this module handles (mouse, keyboard, menu, rename, changes). `None` = pass on to
/// desk_proc/DefWindowProc.
pub fn desk_icons_on_message(_h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if let Some(r) = menu_msg(m, wp, lp) {
        return Some(r);
    }
    match m {
        WM_LBUTTONDOWN => on_lbutton_down(lparam_pt(lp), wp.0 as u32),
        WM_MOUSEMOVE => on_mouse_move(lparam_pt(lp), wp.0 as u32),
        WM_LBUTTONUP => on_lbutton_up(),
        WM_CAPTURECHANGED => {
            let mq = {
                let mut st = DESK_STATE.borrow_mut();
                st.press = None;
                st.marquee.take()
            };
            if mq.is_some() {
                invalidate_all();
            }
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            let old = {
                let mut st = DESK_STATE.borrow_mut();
                st.tracking_leave = false;
                std::mem::replace(&mut st.hover, -1)
            };
            invalidate_icon(old);
        }
        WM_LBUTTONDBLCLK => {
            let p = lparam_pt(lp);
            if let Some(i) = hit(p.x, p.y) {
                select_only(i);
                open_icon(i);
            }
        }
        WM_RBUTTONDOWN => {
            let p = lparam_pt(lp);
            let _ = unsafe { SetFocus(Some(desk_hwnd())) };
            if let Some(i) = hit(p.x, p.y) {
                if !DESK_STATE.borrow().icons[i].selected {
                    select_only(i);
                }
            }
        }
        WM_RBUTTONUP => {
            let p = lparam_pt(lp);
            let shift = wp.0 as u32 & 0x4 != 0;
            if let Some(i) = hit(p.x, p.y) {
                if !DESK_STATE.borrow().icons[i].selected {
                    select_only(i);
                }
                item_menu(to_screen(p), shift);
            } else {
                clear_selection();
                desk_background_menu(to_screen(p));
            }
        }
        WM_CONTEXTMENU => {
            // Only from the keyboard (menu key / Shift+F10); a right click is handled in WM_RBUTTONUP.
            if lp.0 as i32 != -1 {
                return Some(LRESULT(0));
            }
            let sel = selected_indices();
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            if let Some(&i) = sel.first() {
                item_menu(to_screen(icon_center(i)), shift);
            } else {
                let wa = work_area();
                desk_background_menu(POINT { x: wa.left + 40, y: wa.top + 40 });
            }
        }
        WM_KEYDOWN => {
            if !on_key(wp.0 as u32) {
                return None;
            }
        }
        WM_SYSKEYDOWN if wp.0 == VK_RETURN.0 as usize => verb_on_selection("properties"),
        WM_DESK_LAYER => draw_layer(),
        WM_DESK_NOTIFY => on_notify(wp, lp),
        WM_DESK_RENAME_END => end_rename(wp.0 != 0),
        WM_TIMER if wp.0 == T_DESK_RELOAD => {
            let _ = unsafe { KillTimer(Some(desk_hwnd()), T_DESK_RELOAD) };
            desk_icons_update();
        }
        WM_DPICHANGED => {
            schedule_reload(100);
            return None;
        }
        WM_SETTINGCHANGE => {
            // The icon title font, icon metrics or ShellState (hidden extensions) changed.
            let w = wp.0 as u32;
            if w == SPI_SETICONTITLELOGFONT.0 || w == SPI_SETICONMETRICS.0 || w == 0 {
                schedule_reload(300);
            }
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
