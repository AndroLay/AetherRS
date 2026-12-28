//! Subclasses `SHELLDLL_DefView` inside `IExplorerBrowser` so right-clicking files or folders in
//! Aether File Explorer displays a sleek Win11 Mica rounded context menu (matching our desktop
//! context menu with quick Cut/Copy/Paste/Rename/Delete toolbar, Fluent icons, shortcut badges,
//! and a "Show more options" item that opens the full native Windows `IContextMenu` with every
//! installed shell extension). Shift+Right-click jumps directly to the classic full menu.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;

use super::archive;

use windows::core::{Interface, BOOL, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, IContextMenu, IContextMenu2, IContextMenu3, IFolderView2, IShellItem,
    IShellView, RemoveWindowSubclass, SetWindowSubclass, BHID_DataObject, BHID_SFUIObject,
    CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX,
    GCS_VERBW, SIGDN_FILESYSPATH, SVSI_EDIT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::canvas::{Canvas, Color, Font, Rect};

const CMIC_MASK_UNICODE: u32 = 0x0000_4000;

use crate::files::app::{fm_active, fm_current_view, fm_with_win};
use crate::files::openwith::{self, OpenWithMenu, OW_CMD_CHOOSE, OW_CMD_FIRST};
use crate::wide::{from_wide, pcw, to_wide_z};

const SUBCLASS_ID: usize = 0x5731_434D; // "W1CM"
const SUBCLASS_ITEMS_ID: usize = 0x5731_4954; // "W1IT"
const SUBCLASS_HOST_ID: usize = 0x5731_4842; // "W1HB"

/// Paint exposed outer container areas of ExplorerBrowserControl / SHELLDLL_DefView (never DirectUIHWND)
/// with the exact ItemsView surface color so horizontal resize never exposes a solid white strip (V7)
/// while leaving DirectUIHWND's native selection highlights and blue marquee box untouched (V37).
unsafe fn paint_view_surface_bkgnd(wp: WPARAM) {
    let hdc = windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut c_void);
    if !hdc.0.is_null() {
        let mut rc = RECT::default();
        if windows::Win32::Graphics::Gdi::GetClipBox(hdc, &mut rc).0 > 0 {
            let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
            // Match Windows 11 ItemsView canvas (#191919 dark / #FFFFFF light).
            let bg = if dark { 0x191919 } else { 0xFFFFFF };
            crate::files::chrome::fill(hdc, &rc, bg);
        }
    }
}

unsafe extern "system" fn host_bg_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND {
        paint_view_surface_bkgnd(wp);
        return LRESULT(1);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(host_bg_subclass), uid);
    }
    DefSubclassProc(h, msg, wp, lp)
}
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

/// Attach `items_subclass` to `DirectUIHWND` / `SysListView32` children of `SHELLDLL_DefView`
/// so double-clicking or pressing Enter on a file routes through `openwith::activate_file`
/// and NEVER triggers Windows 11's broken UWP `OpenWith.exe` dialog.
fn attach_item_children(view_hwnd: HWND, frame_hwnd: HWND) {
    unsafe extern "system" fn enum_cb(child: HWND, lp: LPARAM) -> BOOL {
        let cls = class_name(child);
        if cls.eq_ignore_ascii_case("DirectUIHWND") || cls.eq_ignore_ascii_case("SysListView32") {
            let _ = SetWindowSubclass(child, Some(items_subclass), SUBCLASS_ITEMS_ID, lp.0 as usize);
        }
        BOOL(1)
    }
    let _ = unsafe { EnumChildWindows(Some(view_hwnd), Some(enum_cb), LPARAM(frame_hwnd.0 as isize)) };
}

/// Attach the context-menu & file-activation subclasses to `SHELLDLL_DefView` and its item view.
pub(crate) fn attach(sv: &IShellView, frame_hwnd: HWND) {
    let Ok(view_hwnd) = (unsafe { sv.GetWindow() }) else {
        return;
    };
    if view_hwnd.0.is_null() {
        return;
    }
    let _ = unsafe { SetWindowSubclass(view_hwnd, Some(defview_subclass), SUBCLASS_ID, frame_hwnd.0 as usize) };
    if let Ok(parent) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(view_hwnd) } {
        if !parent.0.is_null() && parent != frame_hwnd {
            let _ = unsafe { SetWindowSubclass(parent, Some(host_bg_subclass), SUBCLASS_HOST_ID, 0) };
        }
    }
    attach_item_children(view_hwnd, frame_hwnd);
    let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
    crate::files::bar::apply_view_theme(view_hwnd, dark);
}

/// The one folder that is selected (or focused when `require_selected == false`).
/// ZIP archives (`SFGAO_STREAM`) and `.lnk` shortcuts (`SFGAO_LINK`) are excluded.
fn selected_folder(sv: &IShellView, require_selected: bool) -> Option<windows::Win32::UI::Shell::IShellItem> {
    use windows::Win32::System::SystemServices::{SFGAO_FLAGS, SFGAO_FOLDER, SFGAO_LINK, SFGAO_STREAM};
    // SAFETY: questions to the view and its items on their own thread.
    unsafe {
        let fv2 = sv.cast::<IFolderView2>().ok()?;
        let selected = fv2
            .GetSelection(false)
            .ok()
            .filter(|sel| sel.GetCount().unwrap_or(0) == 1)
            .and_then(|sel| sel.GetItemAt(0).ok());
        let it = if require_selected {
            selected?
        } else {
            selected.or_else(|| {
                let idx = fv2.GetFocusedItem().ok()?;
                (idx >= 0)
                    .then(|| fv2.GetItem::<windows::Win32::UI::Shell::IShellItem>(idx).ok())
                    .flatten()
            })?
        };
        let mask = SFGAO_FOLDER.0 | SFGAO_STREAM.0 | SFGAO_LINK.0;
        let a = it.GetAttributes(SFGAO_FLAGS(mask)).ok()?;
        (a.0 & mask == SFGAO_FOLDER.0).then_some(it)
    }
}

/// Navigate an activated folder in the current window and tab instead of letting Windows execute
/// `HKCU\Software\Classes\Folder\shell\open\command` (which spawns a new `aetherfiles.exe` window
/// when `DelegateExecute` is cleared in AetherRS replace mode).
fn ask_enter_folder_ex(frame: HWND, sv: &IShellView, require_selected: bool) -> bool {
    // SAFETY: a message to our own window.
    selected_folder(sv, require_selected).is_some()
        && unsafe { PostMessageW(Some(frame), crate::files::state::MSG_ENTER_FOLDER, WPARAM(0), LPARAM(0)) }.is_ok()
}

pub(crate) fn ask_enter_folder(frame: HWND, sv: &IShellView) -> bool {
    ask_enter_folder_ex(frame, sv, true)
}

pub(crate) fn enter_folder(frame: HWND) {
    let Some(sv) = fm_with_win(frame, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten() else { return };
    let Some(it) = selected_folder(&sv, false) else { return };
    // SAFETY: the list belongs to us and is freed below.
    let Ok(pidl) = (unsafe { windows::Win32::UI::Shell::SHGetIDListFromObject(&it) }) else { return };
    fm_with_win(frame, |w| fm_active(w).map(|t| crate::files::app::fm_browse(t, pidl)));
    // SAFETY: made above; browsing keeps a copy of its own.
    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
}

/// Returns `true` when `h` is `SHELLDLL_DefView` or one of its item-view descendants inside `root`
/// (excluding scrollbars, column headers, and in-place rename `Edit` boxes).
pub(crate) fn is_in_shell_item_view(h: HWND, root: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let leaf = class_name(h);
    if leaf.eq_ignore_ascii_case("Edit")
        || leaf.eq_ignore_ascii_case("ScrollBar")
        || leaf.eq_ignore_ascii_case("SysHeader32")
        || leaf.eq_ignore_ascii_case("Button")
        || leaf.eq_ignore_ascii_case("ToolbarWindow32")
    {
        return false;
    }
    let mut cur = h;
    for _ in 0..8 {
        if cur.0.is_null() || cur == root {
            return false;
        }
        if class_name(cur).eq_ignore_ascii_case("SHELLDLL_DefView") {
            return true;
        }
        cur = unsafe { GetParent(cur) }.unwrap_or_default();
    }
    false
}

/// If a single real filesystem file is currently selected in `frame_hwnd`, activate it through
/// our unified `openwith::activate_file` pipeline. Returns `true` when handled (swallows default).
/// When `require_selected` is `true` (mouse double-click), only activates an actually selected item
/// so double-clicking empty whitespace never opens a previously focused file.
pub(crate) fn try_activate_selected_file(frame_hwnd: HWND, require_selected: bool) -> bool {
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }
    if crate::files::picker::active() {
        let sel = fm_with_win(frame_hwnd, crate::files::extras::selected_paths).unwrap_or_default();
        if sel.len() > 1 {
            return crate::files::picker::accept(sel);
        }
    }
    let sv = fm_with_win(frame_hwnd, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten();
    let Some(sv) = sv else { return false };
    if ask_enter_folder_ex(frame_hwnd, &sv, require_selected) {
        return true;
    }
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let selected = unsafe { fv2.GetSelection(false) }
        .ok()
        .filter(|psia| unsafe { psia.GetCount() }.unwrap_or(0) == 1)
        .and_then(|psia| unsafe { psia.GetItemAt(0) }.ok());
    let item = if require_selected {
        selected
    } else {
        selected.or_else(|| {
            let idx = unsafe { fv2.GetFocusedItem() }.ok()?;
            if idx < 0 {
                return None;
            }
            unsafe { fv2.GetItem::<windows::Win32::UI::Shell::IShellItem>(idx) }.ok()
        })
    };
    let Some(it) = item else { return false };
    let Some(path) = fs_path(&it) else { return false };
    if !path.is_file() {
        return false;
    }
    openwith::activate_file(frame_hwnd, &path)
}

fn try_quick_look_selected(frame_hwnd: HWND) -> bool {
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }
    let sv = fm_with_win(frame_hwnd, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten();
    let Some(sv) = sv else { return false };
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let item = unsafe { fv2.GetSelection(false) }
        .ok()
        .filter(|psia| unsafe { psia.GetCount() }.unwrap_or(0) == 1)
        .and_then(|psia| unsafe { psia.GetItemAt(0) }.ok());
    let Some(it) = item else { return false };
    let Some(path) = fs_path(&it) else { return false };
    if !path.is_file() {
        return false;
    }
    crate::files::tags::quick_look_toggle(frame_hwnd, &path);
    true
}

unsafe extern "system" fn items_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(items_subclass), uid);
        }
        WM_LBUTTONDBLCLK => {
            let alt = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU.0 as i32) < 0;
            let ctrl = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if !alt && !ctrl && !shift {
                let frame = HWND(ref_data as *mut c_void);
                if try_activate_selected_file(frame, true) {
                    return LRESULT(0);
                }
            }
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let alt = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU.0 as i32) < 0;
            let ctrl = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if !alt && !ctrl && !shift {
                let frame = HWND(ref_data as *mut c_void);
                if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN.0 {
                    if try_activate_selected_file(frame, false) {
                        return LRESULT(0);
                    }
                } else if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE.0 {
                    if try_quick_look_selected(frame) {
                        return LRESULT(0);
                    }
                }
            }
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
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

// ============================================================================
// Modern Win11 Mica Rounded Context Menu (Matching Desktop Menu Craft)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModAction {
    None,
    Cut,
    Copy,
    Paste,
    Rename,
    BatchRename,
    Delete,
    Open,
    OpenWith,
    OpenWithApp(usize),
    QuickLook,
    TagFile,
    /// The ways to compress, in a small menu of their own.
    Compress,
    CompressAs(archive::Kind),
    Extract,
    ExtractTo,
    OpenNewTab,
    OpenTerminal,
    CopyPath,
    CopyPathMore,
    CopyPathAs(crate::files::extras::CopyPathKind),
    CheckLocks,
    Checksum,
    FolderSize,
    Properties,
    NewFolder,
    NewTextFile,
    Refresh,
    TogglePreview,
    ShowMore,
}

#[derive(Clone)]
struct ModRow {
    action: ModAction,
    glyph: &'static str,
    label: &'static str,
    shortcut: &'static str,
    sep: bool,
    has_submenu: bool,
}

struct SubMenuItem {
    label: String,
    icon: Option<HICON>,
    action: ModAction,
    sep: bool,
}

#[derive(Clone)]
struct QuickBtn {
    action: ModAction,
    glyph: &'static str,
    label: &'static str,
}

struct ModMenuState {
    dark: bool,
    scale: f32,
    w_dip: f32,
    h_dip: f32,
    wa: RECT,
    hwnd: HWND,
    quick: Vec<QuickBtn>,
    rows: Vec<ModRow>,
    hov_q: i32,
    hov_r: i32,
    chosen: ModAction,
    done: bool,
    tracking: bool,
    cv: Option<Canvas>,
    // Cascading side flyout (e.g. "Open with >")
    sub_items: Vec<SubMenuItem>,
    sub_hwnd: HWND,
    sub_w_dip: f32,
    sub_h_dip: f32,
    sub_hov: i32,
    sub_tracking: bool,
    sub_parent_row: i32,
    sub_cv: Option<Canvas>,
}

thread_local! {
    static MOD_MENU: RefCell<Option<ModMenuState>> = const { RefCell::new(None) };
}

const MOD_CLS: &str = "AetherRSFilesCtxMenu";
const MOD_SUB_CLS: &str = "AetherRSFilesCtxSub";
const SUB_OPEN_TIMER: usize = 1;
const SUB_CLOSE_TIMER: usize = 2;

fn ensure_mod_class() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let cls = to_wide_z(MOD_CLS);
        let hinst: windows::Win32::Foundation::HINSTANCE =
            unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into() };
        let cur = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(mod_menu_proc),
            hInstance: hinst,
            hCursor: cur,
            lpszClassName: pcw(&cls),
            ..Default::default()
        };
        let sub_cls = to_wide_z(MOD_SUB_CLS);
        let swc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(mod_sub_proc),
            hInstance: hinst,
            hCursor: cur,
            lpszClassName: pcw(&sub_cls),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassExW(&wc);
            let _ = RegisterClassExW(&swc);
        }
    });
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn draw_mod_icon(c: &Canvas, action: ModAction, glyph: &str, f_ic: &Font, cx: f32, cy: f32, dark: bool, acc: Color, text: Color) {
    let blue = if dark { c_rgba(96, 205, 255, 1.0) } else { c_rgba(0, 103, 192, 1.0) };
    let purple = if dark { c_rgba(197, 138, 249, 1.0) } else { c_rgba(124, 58, 237, 1.0) };
    let teal = if dark { c_rgba(78, 212, 196, 1.0) } else { c_rgba(15, 118, 110, 1.0) };
    match action {
        ModAction::NewFolder => {
            // A yellow folder (matching desk_menu_ui.rs)
            let hw = 8.0;
            let hh = 6.5;
            c.fill(Rect { left: cx - hw, top: cy - hh, right: cx - 1.0, bottom: cy - hh + 3.5 }, 1.8, c_rgba(226, 165, 36, 1.0));
            c.fill(Rect { left: cx - hw, top: cy - hh + 2.0, right: cx + hw, bottom: cy + hh }, 2.5, c_rgba(248, 200, 68, 1.0));
            c.fill(Rect { left: cx - hw + 1.0, top: cy - hh + 3.2, right: cx + hw - 1.0, bottom: cy - hh + 4.4 }, 0.6, c_rgba(255, 232, 148, 0.85));
        }
        ModAction::OpenTerminal => {
            // A small terminal (matching desk_menu_ui.rs)
            let hw = 8.5;
            let hh = 7.0;
            let r = Rect { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh };
            c.fill(r, 3.0, c_rgba(28, 30, 36, 1.0));
            c.stroke(r, 3.0, c_rgba(255, 255, 255, 0.22), 1.0);
            let f_sm = Font::new("Segoe Fluent Icons", 9.5, 400, true, c.scale);
            c.text("\u{E756}", &f_sm, Rect { left: r.left, top: r.top + 0.5, right: r.right, bottom: r.bottom }, c_rgba(242, 246, 255, 1.0));
        }
        _ => {
            let col = match action {
                ModAction::Open | ModAction::OpenNewTab | ModAction::NewTextFile => blue,
                ModAction::OpenWith | ModAction::TogglePreview => acc,
                ModAction::Properties | ModAction::CheckLocks | ModAction::Checksum | ModAction::FolderSize => purple,
                ModAction::CopyPath | ModAction::CopyPathMore | ModAction::CopyPathAs(_) => teal,
                _ => text,
            };
            c.text(glyph, f_ic, Rect { left: cx - 12.0, top: cy - 12.0, right: cx + 12.0, bottom: cy + 12.0 }, col);
        }
    }
}

impl ModMenuState {
    fn row_y0(&self) -> f32 {
        if self.quick.is_empty() { 6.0 } else { 58.0 }
    }

    fn hit_test(&self, xd: f32, yd: f32) -> (i32, i32) {
        if !self.quick.is_empty() && yd >= 6.0 && yd <= 48.0 {
            let n = self.quick.len() as f32;
            let pad = 7.0;
            let bw = (self.w_dip - pad * 2.0) / n;
            let idx = ((xd - pad) / bw).floor() as i32;
            if idx >= 0 && (idx as usize) < self.quick.len() {
                return (idx, -1);
            }
        }
        let mut y = self.row_y0();
        for (i, r) in self.rows.iter().enumerate() {
            let rh = if r.sep { 9.0 } else { 34.0 };
            if !r.sep && yd >= y && yd < y + rh && xd >= 5.0 && xd <= self.w_dip - 5.0 {
                return (-1, i as i32);
            }
            y += rh;
        }
        (-1, -1)
    }

    fn move_hover(&mut self, dir: i32) {
        let valid: Vec<i32> = self.rows.iter().enumerate().filter(|(_, r)| !r.sep).map(|(i, _)| i as i32).collect();
        if valid.is_empty() {
            return;
        }
        self.hov_q = -1;
        let cur_pos = valid.iter().position(|&v| v == self.hov_r);
        let next = match cur_pos {
            Some(p) if dir > 0 => (p + 1) % valid.len(),
            Some(p) => (p + valid.len() - 1) % valid.len(),
            None if dir > 0 => 0,
            None => valid.len() - 1,
        };
        self.hov_r = valid[next];
    }

    fn paint(&mut self, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let row_y0 = self.row_y0();
        let rebuild = match self.cv.as_ref() {
            Some(cv) => cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001,
            None => true,
        };
        if rebuild {
            self.cv = Canvas::new(pw, ph, self.scale);
        }
        let Some(c) = self.cv.as_ref() else { return };
        c.set_mica(true);
        c.set_clip(None);
        c.clear_transparent();

        let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
        let acc = c_rgba(ar, ag, ab, 1.0);
        let (veil, hov, text, sub, sep_c, sheen, del_col) = if self.dark {
            (
                aether_core::canvas::tint(true, 0.05),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(246, 248, 252, 0.98),
                c_rgba(166, 174, 192, 0.90),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(255, 255, 255, 0.12),
                c_rgba(248, 113, 113, 1.0),
            )
        } else {
            (
                aether_core::canvas::tint(false, 0.09),
                c_rgba(15, 23, 42, 0.065),
                c_rgba(20, 24, 34, 0.97),
                c_rgba(95, 104, 122, 0.92),
                c_rgba(15, 23, 42, 0.09),
                c_rgba(255, 255, 255, 0.86),
                c_rgba(220, 38, 38, 1.0),
            )
        };
        let full = Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip };
        c.fill(full, 0.0, veil);
        // Ultra-subtle adaptive wallpaper accent tint + 1px top specular highlight (matching desk_menu_ui.rs)
        c.fill(full, 0.0, Color { r: acc.r, g: acc.g, b: acc.b, a: if self.dark { 0.035 } else { 0.024 } });
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: 1.0 }, 0.0, sheen);

        let f_ic = Font::new("Segoe Fluent Icons", 14.5, 400, true, self.scale);
        let f_txt = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);
        let f_sc = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_q = Font::new("Segoe UI Variable Text", 10.0, 400, true, self.scale);

        if !self.quick.is_empty() {
            let n = self.quick.len() as f32;
            let pad = 7.0;
            let gap = 3.0;
            let bw = (self.w_dip - pad * 2.0 - gap * (n - 1.0)) / n;
            for (i, q) in self.quick.iter().enumerate() {
                let x0 = pad + i as f32 * (bw + gap);
                let r = Rect { left: x0, top: 6.0, right: x0 + bw, bottom: 48.0 };
                let is_hot = self.hov_q == i as i32;
                let is_del = q.action == ModAction::Delete;
                if is_hot {
                    let hbg = if is_del {
                        c_rgba(239, 68, 68, if self.dark { 0.22 } else { 0.14 })
                    } else {
                        hov
                    };
                    c.fill(r, 7.0, hbg);
                }
                let ic_col = if is_hot && is_del { del_col } else { text };
                let lb_col = if is_hot && is_del { del_col } else { sub };
                c.text(q.glyph, &f_ic, Rect { left: r.left, top: r.top + 3.0, right: r.right, bottom: r.top + 24.0 }, ic_col);
                c.text(q.label, &f_q, Rect { left: r.left, top: r.top + 24.0, right: r.right, bottom: r.bottom - 2.0 }, lb_col);
            }
            c.fill(Rect { left: 10.0, top: 53.0, right: self.w_dip - 10.0, bottom: 54.0 }, 0.0, sep_c);
        }

        let mut y = row_y0;
        for (i, r) in self.rows.iter().enumerate() {
            if r.sep {
                c.fill(Rect { left: 12.0, top: y + 4.0, right: self.w_dip - 12.0, bottom: y + 5.0 }, 0.0, sep_c);
                y += 9.0;
                continue;
            }
            let rr = Rect { left: 5.0, top: y + 1.0, right: self.w_dip - 5.0, bottom: y + 33.0 };
            if self.hov_r == i as i32 {
                c.fill(rr, 6.0, hov);
                // Fluent 2 left accent focus pill indicator (3x14 DIP, matching desk_menu_ui.rs)
                let py = y + (34.0 - 14.0) * 0.5;
                c.fill(Rect { left: 7.0, top: py, right: 10.0, bottom: py + 14.0 }, 1.5, Color { a: 0.94, ..acc });
            }
            draw_mod_icon(c, r.action, r.glyph, &f_ic, 24.0, y + 17.0, self.dark, acc, text);
            let right_lim = if r.has_submenu {
                self.w_dip - 30.0
            } else if r.shortcut.is_empty() {
                self.w_dip - 14.0
            } else {
                self.w_dip - 78.0
            };
            c.text(r.label, &f_txt, Rect { left: 43.0, top: rr.top, right: right_lim, bottom: rr.bottom }, text);
            if r.has_submenu {
                let f_chev = Font::new("Segoe Fluent Icons", 10.5, 400, true, self.scale);
                c.text("\u{E76C}", &f_chev, Rect { left: self.w_dip - 28.0, top: rr.top, right: self.w_dip - 10.0, bottom: rr.bottom }, sub);
            } else if !r.shortcut.is_empty() {
                c.text(r.shortcut, &f_sc, Rect { left: self.w_dip - 76.0, top: rr.top, right: self.w_dip - 14.0, bottom: rr.bottom }, sub);
            }
            y += 34.0;
        }
        c.blit(hdc);
    }

    fn row_top_dip(&self, idx: usize) -> f32 {
        let mut y = self.row_y0();
        for (i, r) in self.rows.iter().enumerate() {
            if i == idx {
                return y;
            }
            y += if r.sep { 9.0 } else { 34.0 };
        }
        y
    }

    fn sub_hit_test(&self, xd: f32, yd: f32) -> i32 {
        let mut y = 6.0f32;
        for (i, it) in self.sub_items.iter().enumerate() {
            let rh = if it.sep { 9.0 } else { 34.0 };
            if !it.sep && yd >= y && yd < y + rh && xd >= 5.0 && xd <= self.sub_w_dip - 5.0 {
                return i as i32;
            }
            y += rh;
        }
        -1
    }

    fn paint_sub(&mut self, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let pw = (self.sub_w_dip * self.scale).round() as i32;
        let ph = (self.sub_h_dip * self.scale).round() as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let rebuild = match self.sub_cv.as_ref() {
            Some(cv) => cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001,
            None => true,
        };
        if rebuild {
            self.sub_cv = Canvas::new(pw, ph, self.scale);
        }
        let Some(c) = self.sub_cv.as_ref() else { return };
        c.set_mica(true);
        c.set_clip(None);
        c.clear_transparent();

        let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
        let acc = c_rgba(ar, ag, ab, 1.0);
        let (veil, hov, text, sep_c, sheen) = if self.dark {
            (
                aether_core::canvas::tint(true, 0.05),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(246, 248, 252, 0.98),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(255, 255, 255, 0.12),
            )
        } else {
            (
                aether_core::canvas::tint(false, 0.09),
                c_rgba(15, 23, 42, 0.065),
                c_rgba(20, 24, 34, 0.97),
                c_rgba(15, 23, 42, 0.09),
                c_rgba(255, 255, 255, 0.86),
            )
        };
        let full = Rect { left: 0.0, top: 0.0, right: self.sub_w_dip, bottom: self.sub_h_dip };
        c.fill(full, 0.0, veil);
        c.fill(full, 0.0, Color { r: acc.r, g: acc.g, b: acc.b, a: if self.dark { 0.035 } else { 0.024 } });
        c.fill(Rect { left: 0.0, top: 0.0, right: self.sub_w_dip, bottom: 1.0 }, 0.0, sheen);

        let f_ic = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);
        let f_txt = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);

        let mut y = 6.0f32;
        for (i, it) in self.sub_items.iter().enumerate() {
            if it.sep {
                c.fill(Rect { left: 12.0, top: y + 4.0, right: self.sub_w_dip - 12.0, bottom: y + 5.0 }, 0.0, sep_c);
                y += 9.0;
                continue;
            }
            let rr = Rect { left: 5.0, top: y + 1.0, right: self.sub_w_dip - 5.0, bottom: y + 33.0 };
            if self.sub_hov == i as i32 {
                c.fill(rr, 6.0, hov);
                let py = y + (34.0 - 14.0) * 0.5;
                c.fill(Rect { left: 7.0, top: py, right: 10.0, bottom: py + 14.0 }, 1.5, Color { a: 0.94, ..acc });
            }
            if let Some(ic) = it.icon {
                c.icon(ic, 16.0, y + 9.0, 16.0);
            } else {
                let glyph = if it.action == ModAction::OpenWith { "\u{E7AC}" } else { "\u{E74C}" };
                c.text(glyph, &f_ic, Rect { left: 12.0, top: rr.top, right: 36.0, bottom: rr.bottom }, acc);
            }
            c.text(&it.label, &f_txt, Rect { left: 40.0, top: rr.top, right: self.sub_w_dip - 12.0, bottom: rr.bottom }, text);
            y += 34.0;
        }
        c.blit(hdc);
    }

    fn close_sub(&mut self) {
        if !self.sub_hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.sub_hwnd, SW_HIDE);
            }
        }
        self.sub_hov = -1;
        self.sub_parent_row = -1;
        self.sub_tracking = false;
    }

    fn open_sub_for_row(&mut self, row_idx: i32) {
        if self.sub_items.is_empty() || row_idx < 0 || (row_idx as usize) >= self.rows.len() {
            return;
        }
        if !self.rows[row_idx as usize].has_submenu {
            return;
        }
        let mut prc = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut prc) }.is_err() {
            return;
        }
        let pw = (self.sub_w_dip * self.scale).round() as i32;
        let ph = (self.sub_h_dip * self.scale).round() as i32;
        let row_y = (self.row_top_dip(row_idx as usize) * self.scale).round() as i32;
        let mut sx = prc.right - (4.0 * self.scale).round() as i32;
        if sx + pw > self.wa.right - 6 {
            sx = (prc.left - pw + (4.0 * self.scale).round() as i32).max(self.wa.left + 6);
        }
        let mut sy = prc.top + row_y - (6.0 * self.scale).round() as i32;
        if sy + ph > self.wa.bottom - 6 {
            sy = (self.wa.bottom - 6 - ph).max(self.wa.top + 6);
        }
        if sy < self.wa.top + 6 {
            sy = self.wa.top + 6;
        }

        if self.sub_hwnd.0.is_null() {
            let cls = to_wide_z(MOD_SUB_CLS);
            if let Ok(sh) = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    pcw(&cls),
                    PCWSTR::null(),
                    WS_POPUP,
                    sx,
                    sy,
                    pw,
                    ph,
                    Some(self.hwnd),
                    None,
                    Some(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into()),
                    None,
                )
            } {
                unsafe {
                    let d = BOOL(self.dark as i32);
                    let corner = DWMWCP_ROUND;
                    let backdrop: i32 = 1;
                    let bcol: u32 = if self.dark { 0x0046_423E } else { 0x00D6_D2CE };
                    let _ = DwmSetWindowAttribute(sh, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_BORDER_COLOR, &bcol as *const u32 as _, 4);
                    let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                    let _ = DwmExtendFrameIntoClientArea(sh, &m);
                }
                self.sub_hwnd = sh;
            }
        }
        if !self.sub_hwnd.0.is_null() {
            self.sub_parent_row = row_idx;
            self.sub_hov = -1;
            unsafe {
                let _ = SetWindowPos(
                    self.sub_hwnd,
                    Some(HWND_TOPMOST),
                    sx,
                    sy,
                    pw,
                    ph,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(self.sub_hwnd), None, false);
            }
        }
    }

    fn sub_visible(&self) -> bool {
        !self.sub_hwnd.0.is_null() && unsafe { IsWindowVisible(self.sub_hwnd) }.as_bool()
    }
}

unsafe extern "system" fn mod_sub_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint_sub(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut changed = false;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let _ = KillTimer(Some(st.hwnd), SUB_CLOSE_TIMER);
                    if !st.sub_tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        st.sub_tracking = true;
                    }
                    // Keep the parent "Open with" row highlighted while cursor is inside its flyout.
                    if st.sub_parent_row >= 0 && st.hov_r != st.sub_parent_row {
                        st.hov_r = st.sub_parent_row;
                        let _ = InvalidateRect(Some(st.hwnd), None, false);
                    }
                    let nh = st.sub_hit_test(x / st.scale, y / st.scale);
                    if nh != st.sub_hov {
                        st.sub_hov = nh;
                        changed = true;
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.sub_tracking = false;
                    st.sub_hov = -1;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let hit = st.sub_hit_test(x / st.scale, y / st.scale);
                    if hit >= 0 && (hit as usize) < st.sub_items.len() {
                        st.chosen = st.sub_items[hit as usize].action;
                        st.done = true;
                    }
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

unsafe extern "system" fn mod_menu_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_TIMER => {
            let id = wp.0;
            let _ = KillTimer(Some(h), id);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if id == SUB_OPEN_TIMER {
                        if st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu) {
                            st.open_sub_for_row(st.hov_r);
                        }
                    } else if id == SUB_CLOSE_TIMER {
                        if !st.sub_tracking && !(st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu)) {
                            st.close_sub();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) == WA_INACTIVE as usize {
                let other = HWND(lp.0 as *mut c_void);
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if other != st.sub_hwnd && other != st.hwnd {
                            st.done = true;
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() {
                            st.close_sub();
                        } else {
                            st.done = true;
                        }
                    }
                });
            } else if vk == VK_RIGHT.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu) {
                            st.open_sub_for_row(st.hov_r);
                            if !st.sub_items.is_empty() {
                                st.sub_hov = 0;
                                let _ = InvalidateRect(Some(st.sub_hwnd), None, false);
                            }
                        }
                    }
                });
            } else if vk == VK_LEFT.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() {
                            st.close_sub();
                        }
                    }
                });
            } else if vk == VK_DOWN.0 || vk == VK_UP.0 {
                let dir = if vk == VK_DOWN.0 { 1 } else { -1 };
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() && st.sub_hov >= 0 {
                            let valid: Vec<i32> = st.sub_items.iter().enumerate().filter(|(_, r)| !r.sep).map(|(i, _)| i as i32).collect();
                            if !valid.is_empty() {
                                let cur = valid.iter().position(|&v| v == st.sub_hov);
                                let next = match cur {
                                    Some(p) if dir > 0 => (p + 1) % valid.len(),
                                    Some(p) => (p + valid.len() - 1) % valid.len(),
                                    None => 0,
                                };
                                st.sub_hov = valid[next];
                                let _ = InvalidateRect(Some(st.sub_hwnd), None, false);
                            }
                        } else {
                            st.move_hover(dir);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
            } else if vk == VK_RETURN.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() && st.sub_hov >= 0 && (st.sub_hov as usize) < st.sub_items.len() {
                            st.chosen = st.sub_items[st.sub_hov as usize].action;
                            st.done = true;
                        } else if st.hov_r >= 0 {
                            st.chosen = st.rows[st.hov_r as usize].action;
                            st.done = true;
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut changed = false;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        st.tracking = true;
                    }
                    let (hq, hr) = st.hit_test(x / st.scale, y / st.scale);
                    if hq != st.hov_q || hr != st.hov_r {
                        st.hov_q = hq;
                        st.hov_r = hr;
                        changed = true;
                        let on_sub_row = hr >= 0 && st.rows.get(hr as usize).is_some_and(|r| r.has_submenu);
                        if on_sub_row {
                            let _ = KillTimer(Some(h), SUB_CLOSE_TIMER);
                            if !st.sub_visible() {
                                SetTimer(Some(h), SUB_OPEN_TIMER, 110, None);
                            }
                        } else {
                            let _ = KillTimer(Some(h), SUB_OPEN_TIMER);
                            if st.sub_visible() {
                                SetTimer(Some(h), SUB_CLOSE_TIMER, 110, None);
                            }
                        }
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    let _ = KillTimer(Some(h), SUB_OPEN_TIMER);
                    // Preserve hover highlight on the parent row while the side flyout is open.
                    if st.sub_visible() && st.sub_parent_row >= 0 {
                        st.hov_q = -1;
                        st.hov_r = st.sub_parent_row;
                    } else {
                        st.hov_q = -1;
                        st.hov_r = -1;
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (hq, hr) = st.hit_test(x / st.scale, y / st.scale);
                    if hq >= 0 {
                        st.chosen = st.quick[hq as usize].action;
                    } else if hr >= 0 {
                        st.chosen = st.rows[hr as usize].action;
                    }
                    st.done = true;
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

fn run_modern_popup(owner: HWND, pt: POINT, dark: bool, quick: Vec<QuickBtn>, rows: Vec<ModRow>) -> ModAction {
    run_modern_popup_with_sub(owner, pt, dark, quick, rows, Vec::new())
}

fn run_modern_popup_with_sub(
    owner: HWND,
    pt: POINT,
    dark: bool,
    quick: Vec<QuickBtn>,
    rows: Vec<ModRow>,
    sub_items: Vec<SubMenuItem>,
) -> ModAction {
    ensure_mod_class();
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as f32;
    let scale = dpi / 96.0;
    let w_dip = 272.0f32;
    let body_h: f32 = rows.iter().map(|r| if r.sep { 9.0 } else { 34.0 }).sum();
    let h_dip = (if quick.is_empty() { 6.0 } else { 58.0 }) + body_h + 6.0;
    let pw = (w_dip * scale).round() as i32;
    let ph = (h_dip * scale).round() as i32;

    let sub_w_dip = 248.0f32;
    let sub_body_h: f32 = sub_items.iter().map(|r| if r.sep { 9.0 } else { 34.0 }).sum();
    let sub_h_dip = (sub_body_h + 12.0).max(46.0);

    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let wa = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
    };
    let mut x = pt.x;
    let mut y = pt.y;
    if x + pw > wa.right - 6 {
        x = (pt.x - pw).max(wa.left + 6);
    }
    if y + ph > wa.bottom - 6 {
        y = (pt.y - ph).max(wa.top + 6);
    }

    MOD_MENU.with(|c| {
        *c.borrow_mut() = Some(ModMenuState {
            dark,
            scale,
            w_dip,
            h_dip,
            wa,
            hwnd: HWND::default(),
            quick,
            rows,
            hov_q: -1,
            hov_r: -1,
            chosen: ModAction::None,
            done: false,
            tracking: false,
            cv: None,
            sub_items,
            sub_hwnd: HWND::default(),
            sub_w_dip,
            sub_h_dip,
            sub_hov: -1,
            sub_tracking: false,
            sub_parent_row: -1,
            sub_cv: None,
        });
    });

    let cls = to_wide_z(MOD_CLS);
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            pcw(&cls),
            PCWSTR::null(),
            WS_POPUP,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into()),
            None,
        )
    }) else {
        if let Some(st) = MOD_MENU.with(|c| c.borrow_mut().take()) {
            for it in st.sub_items {
                if let Some(ic) = it.icon {
                    let _ = unsafe { DestroyIcon(ic) };
                }
            }
        }
        return ModAction::None;
    };
    MOD_MENU.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            st.hwnd = hwnd;
        }
    });

    unsafe {
        let d = BOOL(dark as i32);
        let corner = DWMWCP_ROUND;
        // DWMSBT_NONE: an opaque, pixel-exact surface like the desktop menu. A translucent veil over
        // DWM acrylic made text and icons look soft (blurred content bled through every pixel).
        let backdrop: i32 = 1;
        let bcol: u32 = if dark { 0x0046_423E } else { 0x00D6_D2CE };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &bcol as *const u32 as _, 4);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    let mut msg = MSG::default();
    loop {
        let done = MOD_MENU.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.done).unwrap_or(true));
        if done {
            break;
        }
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let state_opt = MOD_MENU.with(|c| c.borrow_mut().take());
    let mut chosen = ModAction::None;
    if let Some(st) = state_opt {
        chosen = st.chosen;
        if !st.sub_hwnd.0.is_null() {
            let _ = unsafe { DestroyWindow(st.sub_hwnd) };
        }
        for it in st.sub_items {
            if let Some(ic) = it.icon {
                let _ = unsafe { DestroyIcon(ic) };
            }
        }
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), SUB_OPEN_TIMER);
        let _ = KillTimer(Some(hwnd), SUB_CLOSE_TIMER);
        let _ = DestroyWindow(hwnd);
    }
    chosen
}

fn copy_text_clip(owner: HWND, text: &str) {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let w = to_wide_z(text);
    unsafe {
        if OpenClipboard(Some(owner)).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
                let p = GlobalLock(hmem) as *mut u16;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                    let _ = GlobalUnlock(hmem);
                    let _ = SetClipboardData(13 /* CF_UNICODETEXT */, Some(windows::Win32::Foundation::HANDLE(hmem.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

fn invoke_verb(cm: &IContextMenu, frame_hwnd: HWND, pt: POINT, verb: &str) {
    let verb_a = std::ffi::CString::new(verb).unwrap_or_default();
    let verb_w = to_wide_z(verb);
    let mut ici: CMINVOKECOMMANDINFOEX = unsafe { std::mem::zeroed() };
    ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32;
    ici.fMask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
    ici.hwnd = frame_hwnd;
    ici.lpVerb = PCSTR(verb_a.as_ptr() as *const u8);
    ici.lpVerbW = pcw(&verb_w);
    ici.nShow = SW_SHOWNORMAL.0;
    ici.ptInvoke = pt;
    crate::files::ops::mark_shell_op();
    let _ = unsafe { cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _) };
}

fn resolve_popup_pt(view_hwnd: HWND, fv2: &IFolderView2, lp: LPARAM) -> POINT {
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
    pt
}

/// Show the classic full native Windows `IContextMenu` with every shell extension + upgraded "Open with".
fn show_classic_selection_menu(
    view_hwnd: HWND,
    frame_hwnd: HWND,
    dark: bool,
    sv: &IShellView,
    fv2: &IFolderView2,
    psia: &windows::Win32::UI::Shell::IShellItemArray,
    single_file: Option<&PathBuf>,
    pt: POINT,
    shift: bool,
) -> bool {
    let Ok(cm) = (unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) }) else {
        return false;
    };
    let site = cm.cast::<IObjectWithSite>().ok();
    if let Some(s) = site.as_ref() {
        let _ = unsafe { s.SetSite(sv) };
    }
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        if let Some(s) = site {
            let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
        }
        return false;
    };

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

    let dpi = unsafe { GetDpiForWindow(frame_hwnd) }.max(96) as i32;
    let icon_px = (16 * dpi) / 96;
    let mut ow_opt: Option<OpenWithMenu> = None;
    if let Some(fp) = single_file {
        if let Some(ow) = openwith::build_submenu(fp, icon_px) {
            let title = to_wide_z("Open wit&h");
            if let Some(slot) = find_openwith_slot(&cm, menu) {
                let _ = unsafe { DeleteMenu(menu, slot, MF_BYPOSITION) };
                let _ = unsafe { InsertMenuW(menu, slot, MF_BYPOSITION | MF_POPUP, ow.menu.0 as usize, pcw(&title)) };
            } else {
                let pos = if unsafe { GetMenuItemCount(Some(menu)) } > 0 { 1 } else { 0 };
                let _ = unsafe { InsertMenuW(menu, pos, MF_BYPOSITION | MF_POPUP, ow.menu.0 as usize, pcw(&title)) };
            }
            ow_opt = Some(ow);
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

    let data_obj = if cmd >= OW_CMD_FIRST {
        unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok()
    } else {
        None
    };

    if cmd == OW_CMD_CHOOSE {
        if let Some(fp) = single_file {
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
        if let (Some(fp), Some(ref ow)) = (single_file, &ow_opt) {
            if let Some(app) = ow.handlers.get(idx) {
                let _ = openwith::invoke_handler(frame_hwnd, app, data_obj.as_ref(), fp);
            }
        }
    } else if cmd >= CM_FIRST && cmd <= CM_LAST {
        let verb = command_verb(&cm, cmd);
        if verb == "openas" {
            if let Some(fp) = single_file {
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
        } else if verb == "open" && single_file.is_some_and(|fp| openwith::activate_file(frame_hwnd, fp)) {
            // Handled via unified activation.
        } else if verb == "rename" {
            if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                let _ = unsafe { fv2.SelectItem(fi, SVSI_EDIT.0 as u32) };
            }
        } else if verb == "delete" {
            let handled = fm_with_win(frame_hwnd, |w| {
                if crate::files::extras::in_recycle_bin(w) {
                    false
                } else {
                    crate::files::ops::delete_selection(w, shift);
                    true
                }
            })
            .unwrap_or(false);
            if !handled {
                let mut ici: CMINVOKECOMMANDINFOEX = unsafe { std::mem::zeroed() };
                ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32;
                ici.fMask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
                ici.hwnd = frame_hwnd;
                ici.lpVerb = PCSTR((cmd - CM_FIRST) as usize as *const u8);
                ici.lpVerbW = PCWSTR((cmd - CM_FIRST) as usize as *const u16);
                ici.nShow = SW_SHOWNORMAL.0;
                ici.ptInvoke = pt;
                crate::files::ops::mark_shell_op();
                let _ = unsafe { cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _) };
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
            if !matches!(verb.as_str(), "copy" | "cut" | "properties") {
                crate::files::ops::mark_shell_op();
            }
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

/// Show our modern Mica context menu (or classic menu directly when Shift is held).
fn show_selection_context_menu(view_hwnd: HWND, frame_hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    let target = HWND(wp.0 as *mut c_void);
    if class_name(target).eq_ignore_ascii_case("SysHeader32") {
        return false;
    }
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }

    let Some((dark, sv)) = fm_with_win(frame_hwnd, |w| {
        (w.dark, fm_active(w).and_then(|t| fm_current_view(t)))
    })
    .and_then(|(dark, sv)| sv.map(|s| (dark, s))) else {
        return false;
    };
    // Recycle Bin: the native DefView menu has Restore, Delete, Empty Recycle Bin and Properties.
    if fm_with_win(frame_hwnd, |w| crate::files::extras::in_recycle_bin(w)).unwrap_or(false) {
        return false;
    }
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let pt = resolve_popup_pt(view_hwnd, &fv2, lp);

    let sel_res = unsafe { fv2.GetSelection(false) };
    let count = sel_res.as_ref().ok().and_then(|a| unsafe { a.GetCount() }.ok()).unwrap_or(0);

    // ── Background right-click (no items selected) ──────────────────────────
    if count == 0 {
        if shift {
            return false; // Shift+right-click -> native DefView classic menu directly
        }
        let rows = vec![
            ModRow { action: ModAction::NewFolder, glyph: "\u{E8F4}", label: "New folder", shortcut: "Ctrl+Shift+N", sep: false, has_submenu: false },
            ModRow { action: ModAction::NewTextFile, glyph: "\u{E8A5}", label: "New text document", shortcut: "", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::Paste, glyph: "\u{E77F}", label: "Paste", shortcut: "Ctrl+V", sep: false, has_submenu: false },
            ModRow { action: ModAction::Refresh, glyph: "\u{E72C}", label: "Refresh", shortcut: "F5", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::OpenTerminal, glyph: "\u{E756}", label: "Open in Terminal", shortcut: "F4", sep: false, has_submenu: false },
            ModRow { action: ModAction::TogglePreview, glyph: "\u{E89F}", label: "Details pane", shortcut: "Alt+P", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::ShowMore, glyph: "\u{E712}", label: "Show more options", shortcut: "Shift+F10", sep: false, has_submenu: false },
        ];
        match run_modern_popup(frame_hwnd, pt, dark, Vec::new(), rows) {
            ModAction::NewFolder => {
                fm_with_win(frame_hwnd, crate::files::ops::new_folder);
                return true;
            }
            ModAction::NewTextFile => {
                fm_with_win(frame_hwnd, crate::files::ops::new_text_file);
                return true;
            }
            ModAction::Paste => {
                let v = to_wide_z("paste");
                fm_with_win(frame_hwnd, |w| crate::files::bar::fm_run_verb(w, true, &v));
                return true;
            }
            ModAction::Refresh => {
                fm_with_win(frame_hwnd, crate::files::bar::fm_nav_refresh);
                return true;
            }
            ModAction::OpenTerminal => {
                fm_with_win(frame_hwnd, crate::files::extras::term_toggle);
                return true;
            }
            ModAction::TogglePreview => {
                fm_with_win(frame_hwnd, |w| crate::files::extras::pane_toggle(w, true));
                return true;
            }
            ModAction::ShowMore => {
                return false; // Let DefSubclassProc open full native background shell menu
            }
            _ => return true,
        }
    }

    // ── Item(s) selected ────────────────────────────────────────────────────
    let Ok(psia) = sel_res else { return false };
    let first_path: Option<PathBuf> = unsafe { psia.GetItemAt(0) }.ok().and_then(|it| fs_path(&it));
    let single_file: Option<PathBuf> = if count == 1 {
        first_path.as_ref().filter(|p| p.is_file()).cloned()
    } else {
        None
    };
    let single_dir: Option<PathBuf> = if count == 1 {
        first_path.as_ref().filter(|p| p.is_dir()).cloned()
    } else {
        None
    };

    if shift {
        return show_classic_selection_menu(view_hwnd, frame_hwnd, dark, &sv, &fv2, &psia, single_file.as_ref(), pt, true);
    }

    let quick = vec![
        QuickBtn { action: ModAction::Cut, glyph: "\u{E8C6}", label: "Cut" },
        QuickBtn { action: ModAction::Copy, glyph: "\u{E8C8}", label: "Copy" },
        QuickBtn { action: ModAction::Paste, glyph: "\u{E77F}", label: "Paste" },
        QuickBtn { action: ModAction::Rename, glyph: "\u{E8AC}", label: "Rename" },
        QuickBtn { action: ModAction::Delete, glyph: "\u{E74D}", label: "Delete" },
    ];
    let ow_apps = single_file
        .as_ref()
        .map(|fp| openwith::quick_submenu_apps(fp))
        .unwrap_or_default();
    let ow_has_sub = single_file
        .as_ref()
        .is_some_and(|fp| openwith::should_show_openwith_submenu(fp, &ow_apps));
    let mut sub_items: Vec<SubMenuItem> = Vec::new();
    if ow_has_sub {
        let dpi = unsafe { GetDpiForWindow(frame_hwnd) }.max(96);
        let icon_px = ((16 * dpi as i32) / 96).max(16);
        for (idx, app) in ow_apps.iter().enumerate() {
            sub_items.push(SubMenuItem {
                label: app.ui_name.clone(),
                icon: openwith::load_app_hicon(app, icon_px),
                action: ModAction::OpenWithApp(idx),
                sep: false,
            });
        }
        sub_items.push(SubMenuItem { label: String::new(), icon: None, action: ModAction::None, sep: true });
        sub_items.push(SubMenuItem {
            label: "Choose another app".into(),
            icon: None,
            action: ModAction::OpenWith,
            sep: false,
        });
    }

    let mut rows = Vec::new();
    rows.push(ModRow { action: ModAction::Open, glyph: "\u{E8E5}", label: "Open", shortcut: "Enter", sep: false, has_submenu: false });
    if single_file.is_some() {
        rows.push(ModRow {
            action: ModAction::OpenWith,
            glyph: "\u{E7AC}",
            label: if ow_has_sub { "Open with" } else { "Open with..." },
            shortcut: "",
            sep: false,
            has_submenu: ow_has_sub,
        });
        rows.push(ModRow { action: ModAction::QuickLook, glyph: "\u{E890}", label: "Quick Look", shortcut: "Space", sep: false, has_submenu: false });
    }
    if single_dir.is_some() {
        rows.push(ModRow { action: ModAction::OpenNewTab, glyph: "\u{E737}", label: "Open in new tab", shortcut: "", sep: false, has_submenu: false });
    }
    if single_file.is_some() || single_dir.is_some() {
        rows.push(ModRow { action: ModAction::TagFile, glyph: "\u{E8EC}", label: "Add / Remove tag...", shortcut: "", sep: false, has_submenu: false });
        if single_file.as_ref().is_some_and(|p| archive::is_archive(p)) {
            rows.push(ModRow { action: ModAction::Extract, glyph: "\u{E8DE}", label: "Extract here", shortcut: "", sep: false, has_submenu: false });
            rows.push(ModRow { action: ModAction::ExtractTo, glyph: "\u{E8B7}", label: "Extract to...", shortcut: "", sep: false, has_submenu: false });
        }
    }
    if count >= 2 {
        rows.push(ModRow { action: ModAction::BatchRename, glyph: "\u{E8AC}", label: "Batch rename...", shortcut: "F2", sep: false, has_submenu: false });
    }
    if first_path.is_some() {
        rows.push(ModRow { action: ModAction::Compress, glyph: "\u{F012}", label: "Compress...", shortcut: "", sep: false, has_submenu: false });
    }
    rows.push(ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false });
    rows.push(ModRow { action: ModAction::CopyPath, glyph: "\u{E71B}", label: "Copy as path", shortcut: "Ctrl+Shift+C", sep: false, has_submenu: false });
    if first_path.is_some() {
        rows.push(ModRow { action: ModAction::CopyPathMore, glyph: "\u{E8C8}", label: "Copy path as...", shortcut: "", sep: false, has_submenu: false });
        rows.push(ModRow { action: ModAction::CheckLocks, glyph: "\u{E72E}", label: "What's using this file?", shortcut: "", sep: false, has_submenu: false });
    }
    if single_file.is_some() {
        rows.push(ModRow { action: ModAction::Checksum, glyph: "\u{E73E}", label: "Verify checksum (SHA-256)...", shortcut: "", sep: false, has_submenu: false });
    }
    if single_dir.is_some() {
        rows.push(ModRow { action: ModAction::FolderSize, glyph: "\u{E9D9}", label: "Calculate folder size", shortcut: "", sep: false, has_submenu: false });
    }
    rows.push(ModRow { action: ModAction::OpenTerminal, glyph: "\u{E756}", label: "Open in Terminal", shortcut: "F4", sep: false, has_submenu: false });
    rows.push(ModRow { action: ModAction::Properties, glyph: "\u{E946}", label: "Properties", shortcut: "Alt+Enter", sep: false, has_submenu: false });
    rows.push(ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false });
    rows.push(ModRow { action: ModAction::ShowMore, glyph: "\u{E712}", label: "Show more options", shortcut: "Shift+F10", sep: false, has_submenu: false });

    let mut act = run_modern_popup_with_sub(frame_hwnd, pt, dark, quick, rows, sub_items);
    if act == ModAction::Compress {
        let row = |k, label| ModRow { action: ModAction::CompressAs(k), glyph: "\u{F012}", label, shortcut: "", sep: false, has_submenu: false };
        let mut ways = vec![
            row(archive::Kind::Zip, "ZIP: opens everywhere"),
            row(archive::Kind::Zst, "TAR.ZST: fastest, for Windows 11"),
            row(archive::Kind::Xz, "TAR.XZ: smallest, takes longer"),
        ];
        if archive::rar().is_some() {
            ways.push(row(archive::Kind::Rar, "RAR: with WinRAR"));
        }
        act = run_modern_popup(frame_hwnd, pt, dark, Vec::new(), ways);
    }
    if act == ModAction::CopyPathMore {
        use crate::files::extras::CopyPathKind;
        let row = |k, label| ModRow { action: ModAction::CopyPathAs(k), glyph: "\u{E71B}", label, shortcut: "", sep: false, has_submenu: false };
        let kinds = vec![
            row(CopyPathKind::Unquoted, "Unquoted path"),
            row(CopyPathKind::FileName, "File name only"),
            row(CopyPathKind::ParentDir, "Parent folder path"),
            row(CopyPathKind::FileUri, "File URI (file:///)"),
            row(CopyPathKind::WslPath, "WSL path (/mnt/...)"),
        ];
        act = run_modern_popup(frame_hwnd, pt, dark, Vec::new(), kinds);
    }
    let frame = frame_hwnd.0 as isize;
    let say = move |text: String, failed: bool| crate::files::wndproc::post_note(frame, text, failed);
    match act {
        ModAction::None | ModAction::Compress => true,
        ModAction::CompressAs(kind) => {
            // SAFETY: the selection lives as long as this menu.
            let n = unsafe { psia.GetCount() }.unwrap_or(0);
            let items: Vec<PathBuf> = (0..n).filter_map(|i| unsafe { psia.GetItemAt(i) }.ok().and_then(|it| fs_path(&it))).collect();
            archive::compress(kind, items, say);
            true
        }
        ModAction::Extract => {
            if let Some(f) = single_file.clone() {
                archive::extract(f, say);
            }
            true
        }
        ModAction::ExtractTo => {
            if let Some(f) = single_file.clone() {
                let start = f.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(dest) = crate::aether_settings::model::pick_folder("Extract archive to...", &start) {
                    archive::extract_to(f, PathBuf::from(dest), say);
                }
            }
            true
        }
        ModAction::ShowMore => {
            show_classic_selection_menu(view_hwnd, frame_hwnd, dark, &sv, &fv2, &psia, single_file.as_ref(), pt, true)
        }
        ModAction::Open => {
            if let Some(ref fp) = single_file {
                if openwith::activate_file(frame_hwnd, fp) {
                    return true;
                }
            } else if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| { let _ = crate::files::app::fm_navigate(w, &s); });
                return true;
            } else if ask_enter_folder(frame_hwnd, &sv) {
                return true;
            }
            if let Ok(cm) = unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) } {
                invoke_verb(&cm, frame_hwnd, pt, "open");
            }
            true
        }
        ModAction::OpenWith => {
            if let Some(ref fp) = single_file {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                openwith::show_dialog(frame_hwnd, fp, pdo);
            }
            true
        }
        ModAction::OpenWithApp(idx) => {
            if let (Some(ref fp), Some(app)) = (&single_file, ow_apps.get(idx)) {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                if !openwith::invoke_handler(frame_hwnd, app, pdo.as_ref(), fp) {
                    openwith::show_dialog(frame_hwnd, fp, pdo);
                }
            }
            true
        }
        ModAction::QuickLook => {
            if let Some(ref fp) = single_file {
                crate::files::tags::quick_look_toggle(frame_hwnd, fp);
            }
            true
        }
        ModAction::TagFile => {
            if let Some(target) = single_file.as_ref().or(single_dir.as_ref()) {
                let existing = crate::files::tags::list_tags();
                let hint: Vec<String> = existing
                    .iter()
                    .map(|t| {
                        if crate::files::tags::has_tag(&t.name, target) {
                            format!("*{}", t.name)
                        } else {
                            t.name.clone()
                        }
                    })
                    .collect();
                let prompt = format!("Toggle or create tag (current: {}):", hint.join(", "));
                if let Some(name) = crate::app_frame::prompt_text(frame_hwnd, "File Tag", &prompt, "Important") {
                    let clean = name.trim();
                    if !clean.is_empty() {
                        let added = if existing.iter().any(|t| t.name.eq_ignore_ascii_case(clean)) {
                            let canonical = existing
                                .iter()
                                .find(|t| t.name.eq_ignore_ascii_case(clean))
                                .map(|t| t.name.as_str())
                                .unwrap_or(clean);
                            crate::files::tags::toggle_tag(canonical, target)
                        } else {
                            crate::files::tags::add_custom_tag(clean, target)
                        };
                        fm_with_win(frame_hwnd, |w| {
                            crate::files::sidebar::refresh_drives(w.sidebar);
                            let msg = if added {
                                format!("Tagged with '{clean}'")
                            } else {
                                format!("Removed tag '{clean}'")
                            };
                            crate::files::app::fm_status(w, &msg, false);
                        });
                    }
                }
            }
            true
        }
        ModAction::OpenNewTab => {
            if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| crate::files::bar::fm_new_tab_at(w, &s));
            }
            true
        }
        ModAction::OpenTerminal => {
            if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| {
                    if !w.term_on {
                        crate::files::extras::term_toggle(w);
                    }
                    if !w.term.0.is_null() {
                        crate::files::term::term_sync(w.term, &s);
                    }
                });
            } else {
                fm_with_win(frame_hwnd, crate::files::extras::term_toggle);
            }
            true
        }
        ModAction::CopyPath => {
            let mut paths = Vec::new();
            for i in 0..count {
                if let Ok(it) = unsafe { psia.GetItemAt(i) } {
                    if let Some(p) = fs_path(&it) {
                        paths.push(format!("\"{}\"", p.display()));
                    }
                }
            }
            if !paths.is_empty() {
                copy_text_clip(frame_hwnd, &paths.join("\r\n"));
            }
            true
        }
        ModAction::Rename => {
            if count >= 2 {
                fm_with_win(frame_hwnd, |w| {
                    let _ = crate::files::ops::rename_begin(w);
                });
            } else if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                let _ = unsafe { fv2.SelectItem(fi, SVSI_EDIT.0 as u32) };
            }
            true
        }
        ModAction::BatchRename => {
            fm_with_win(frame_hwnd, |w| {
                let _ = crate::files::ops::rename_begin(w);
            });
            true
        }
        ModAction::Cut => {
            let v = to_wide_z("cut");
            fm_with_win(frame_hwnd, |w| crate::files::bar::fm_run_verb(w, false, &v));
            true
        }
        ModAction::Copy => {
            let v = to_wide_z("copy");
            fm_with_win(frame_hwnd, |w| crate::files::bar::fm_run_verb(w, false, &v));
            true
        }
        ModAction::Paste => {
            let v = to_wide_z("paste");
            fm_with_win(frame_hwnd, |w| crate::files::bar::fm_run_verb(w, true, &v));
            true
        }
        ModAction::Delete => {
            let v = to_wide_z("delete");
            fm_with_win(frame_hwnd, |w| crate::files::bar::fm_run_verb(w, false, &v));
            true
        }
        ModAction::CopyPathMore => true,
        ModAction::CopyPathAs(kind) => {
            let mut lines = Vec::new();
            for i in 0..count {
                if let Ok(it) = unsafe { psia.GetItemAt(i) } {
                    if let Some(p) = fs_path(&it) {
                        lines.push(crate::files::extras::format_path_as(&p, kind));
                    }
                }
            }
            if !lines.is_empty() {
                copy_text_clip(frame_hwnd, &lines.join("\r\n"));
            }
            true
        }
        ModAction::Checksum => {
            if let Some(fp) = single_file {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    show_checksum_dialog(HWND(owner_raw as *mut c_void), &fp);
                });
            }
            true
        }
        ModAction::FolderSize => {
            if let Some(dp) = single_dir {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    show_folder_size_dialog(HWND(owner_raw as *mut c_void), &dp);
                });
            }
            true
        }
        ModAction::CheckLocks => {
            if let Some(p) = first_path {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    crate::copy_dlg::problem::show_locks_dialog(HWND(owner_raw as *mut c_void), &p);
                });
            }
            true
        }
        ModAction::Properties => {
            if let Ok(cm) = unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) } {
                invoke_verb(&cm, frame_hwnd, pt, "properties");
            }
            true
        }
        _ => true,
    }
}

/// Compute SHA-256, SHA-1, and MD5 off the UI thread and offer to copy SHA-256 to clipboard (`B9`).
fn show_checksum_dialog(owner: HWND, path: &std::path::Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let title = to_wide_z("File Checksum");
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match aether_core::hash::hash_file_all(path) {
        Ok((sha256, sha1, md5)) => {
            let body = format!(
                "{name} ({bytes} bytes)\n\nSHA-256:\n{sha256}\n\nSHA-1:\n{sha1}\n\nMD5:\n{md5}\n\nClick Yes to copy SHA-256 to the clipboard."
            );
            let bw = to_wide_z(&body);
            // SAFETY: NUL-terminated UTF-16 strings; runs on its own worker thread.
            let res = unsafe { MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_YESNO | MB_ICONINFORMATION) };
            if res == IDYES {
                copy_text_clip(owner, &sha256);
            }
        }
        Err(e) => {
            let bw = to_wide_z(&format!("Could not compute checksum for {name}:\n{e}"));
            unsafe { let _ = MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_OK | MB_ICONWARNING); }
        }
    }
}

/// Compute folder size on demand off the UI thread, skipping symlinks and cloud-only OneDrive placeholders (`B3`).
fn show_folder_size_dialog(owner: HWND, root: &std::path::Path) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const MAX_ENTRIES: u64 = 500_000;

    let mut total_bytes: u64 = 0;
    let mut files: u64 = 0;
    let mut folders: u64 = 0;
    let mut skipped_cloud: u64 = 0;
    let mut truncated = false;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            if files + folders >= MAX_ENTRIES {
                truncated = true;
                break;
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                folders += 1;
                stack.push(ent.path());
            } else if ft.is_file() {
                files += 1;
                if let Ok(meta) = ent.metadata() {
                    let attrs = meta.file_attributes();
                    if (attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)) != 0 {
                        skipped_cloud += 1;
                    } else {
                        total_bytes = total_bytes.saturating_add(meta.len());
                    }
                }
            }
        }
        if truncated {
            break;
        }
    }

    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
    let human = format_bytes_human(total_bytes);
    let mut body = format!(
        "{name}\n\nTotal local size: {human} ({total_bytes} bytes)\nFiles: {files}\nSubfolders: {folders}"
    );
    if skipped_cloud > 0 {
        body.push_str(&format!("\nSkipped cloud-only placeholders (not hydrated): {skipped_cloud}"));
    }
    if truncated {
        body.push_str(&format!("\n(Stopped after scanning {MAX_ENTRIES} entries)"));
    }
    let title = to_wide_z("Folder Size");
    let bw = to_wide_z(&body);
    unsafe { let _ = MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_OK | MB_ICONINFORMATION); }
}

fn format_bytes_human(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0usize;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} B") } else { format!("{v:.2} {}", UNITS[u]) }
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
        windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND => {
            paint_view_surface_bkgnd(wp);
            return LRESULT(1);
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            if let Some(r) = forward_menu_msg(msg, wp, lp) {
                return r;
            }
        }
        WM_PARENTNOTIFY => {
            if (wp.0 & 0xFFFF) as u32 == WM_CREATE {
                let frame = HWND(ref_data as *mut c_void);
                attach_item_children(h, frame);
            }
        }
        WM_CONTEXTMENU => {
            let frame = HWND(ref_data as *mut c_void);
            attach_item_children(h, frame);
            if show_selection_context_menu(h, frame, wp, lp) {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
