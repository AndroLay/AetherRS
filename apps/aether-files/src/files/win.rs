//! What every part of a File Explorer window needs: which window and tab are in use, the folder that is open, what is
//! selected in it, the size of a pixel, and the text at the bottom. Uses no other part.

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    _SVGIO, IFolderView2, IShellItem, IShellItemArray,
    IShellView, SIGDN_FILESYSPATH, SVGIO_FLAG_VIEWORDER, SVGIO_SELECTION,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR};

use crate::files::state::{FmTab, FmWin, WINS};
use crate::fm_logic::W12FM_MAXTABS;
use crate::wide::{from_wide, pcw, to_wide_z};
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::{SHCreateItemFromIDList, SHCreateItemFromParsingName};
use windows::core::HSTRING;

/// Replacement for MulDiv(a, b, c) with the same rounding for positive values. Does not need the WindowsProgramming feature.
pub(crate) fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return -1;
    }
    let p = a as i64 * b as i64;
    let half = c as i64 / 2;
    let r = if (p < 0) != (c < 0) { (p - half) / c as i64 } else { (p + half) / c as i64 };
    r as i32
}

/// Scales DIP to pixels.
pub(crate) fn px(dip: i32, dpi: i32) -> i32 {
    mul_div(dip, dpi, 96)
}

/// DpiOf(h): 96 when 0.
pub(crate) fn dpi_of(h: HWND) -> i32 {
    let d = unsafe { GetDpiForWindow(h) } as i32;
    if d == 0 { 96 } else { d }
}

/// An empty RECT.
pub(crate) fn rect0() -> RECT {
    RECT { left: 0, top: 0, right: 0, bottom: 0 }
}

/// Wide text with a trailing NUL (for Win32).
pub(crate) fn wide_z(s: &str) -> Vec<u16> {
    crate::wide::to_wide_z(s)
}

/// Length of a wide string up to NUL (without the NUL).
pub(crate) fn wlen(s: &[u16]) -> usize {
    s.iter().position(|&c| c == 0).unwrap_or(s.len())
}

/// Catch Rust panics before they unwind across an `extern "system" fn` Win32 FFI boundary.
pub(crate) fn guard_wndproc(
    name: &'static str,
    f: impl FnOnce() -> windows::Win32::Foundation::LRESULT,
    fallback: impl FnOnce() -> windows::Win32::Foundation::LRESULT,
) -> windows::Win32::Foundation::LRESULT {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => {
            crate::log::log(&format!("aether-files: recovered from panic in {name}"));
            fallback()
        }
    }
}

/// Replacement for lstrcpynW: copy at most dst.len()-1 characters, then terminate with NUL.
pub(crate) fn copy_wide(dst: &mut [u16], src: &[u16]) {
    if dst.is_empty() {
        return;
    }
    let n = wlen(src).min(dst.len() - 1);
    dst[..n].copy_from_slice(&src[..n]);
    dst[n] = 0;
}

/// Replacement for lstrcatW bounded by dst.len().
pub(crate) fn cat_wide(dst: &mut [u16], src: &[u16]) {
    let start = wlen(dst);
    if start >= dst.len().saturating_sub(1) {
        return;
    }
    let room = dst.len() - 1 - start;
    let n = wlen(src).min(room);
    dst[start..start + n].copy_from_slice(&src[..n]);
    dst[start + n] = 0;
}

/// Copy a NUL-terminated wide string from a Win32 pointer into a Vec (without the NUL).
///
/// SAFETY: the caller guarantees `p` is null or points to a valid NUL-terminated wide string.
pub(crate) unsafe fn pwstr_vec(p: *const u16) -> Vec<u16> {
    let mut v = Vec::new();
    if p.is_null() {
        return v;
    }
    let mut i = 0isize;
    loop {
        let c = *p.offset(i);
        if c == 0 {
            break;
        }
        v.push(c);
        i += 1;
    }
    v
}

/// Free a PIDL with CoTaskMemFree when not null (replaces the conditional CoTaskMemFree in C).
pub(crate) fn free_pidl(p: *mut ITEMIDLIST) {
    if !p.is_null() {
        unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    }
}

/// Find the `Rc<RefCell<FmWin>>` registered for `h` without borrowing the inner `RefCell`.
pub(crate) fn fm_win_rc(h: HWND) -> Option<std::rc::Rc<std::cell::RefCell<FmWin>>> {
    let slots = WINS.borrow();
    slots.iter().find(|(hwnd, _)| *hwnd == h).map(|(_, rc)| rc.clone())
}

/// Execute `f` with `&mut FmWin` when the window exists and is not already mutably borrowed.
/// Eliminates `&'static mut FmWin` aliasing UB during reentrant Win32/COM callbacks.
pub(crate) fn fm_with_win<R>(h: HWND, f: impl FnOnce(&mut FmWin) -> R) -> Option<R> {
    let rc = fm_win_rc(h)?;
    let mut w = rc.try_borrow_mut().ok()?;
    Some(f(&mut w))
}

/// The shell view of a tab, when there is one.
/// Not a separate C function; used to select an item after navigation (/select,).
pub(crate) fn fm_current_view(t: &FmTab) -> Option<IShellView> {
    let eb = t.eb.as_ref()?;
    unsafe { eb.GetCurrentView::<IShellView>() }.ok()
}

/// FmActive: the active tab, if any.
pub(crate) fn fm_active(w: &mut FmWin) -> Option<&mut FmTab> {
    if w.tabs.n <= 0 || w.tabs.active < 0 {
        return None;
    }
    let i = w.tabs.active as usize;
    w.tab.get_mut(i)
}

/// Position of the tab with a given id (replaces the id search in C).
pub(crate) fn tab_pos(w: &FmWin, id: i32) -> Option<usize> {
    let n = w.tabs.n.max(0) as usize;
    (0..n.min(W12FM_MAXTABS)).find(|&i| w.tabs.id[i] == id)
}

/// Status bar text and error flag.
pub(crate) fn fm_status(w: &mut FmWin, text: &str, error: bool) {
    copy_wide(&mut w.status, &crate::wide::to_wide(text));
    w.status_error = error;
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Restore when minimized, then bring to front.
pub(crate) fn fm_focus(w: &FmWin) {
    unsafe {
        if IsIconic(w.h).0 != 0 {
            let _ = ShowWindow(w.h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(w.h);
    }
}

/// Layout of the address box, search box, and tab area.
/// Paint the frame and every child (file view, sidebar, details pane) now, before DWM composes the next
/// frame. Called after each resize or splitter drag (with no FmWin borrow held) so the strip a resize uncovers
/// never shows as unpainted white or black.
pub(crate) fn fm_flush_paint(frame: HWND) {
    use windows::Win32::Graphics::Gdi::{RedrawWindow, UpdateWindow, RDW_INVALIDATE, RDW_NOCHILDREN, RDW_UPDATENOW};
    // SAFETY: frame is our top-level window; repaint the frame chrome synchronously without
    // forcing child ExplorerBrowser (DirectUIHWND) to flash black on every resize/drag pixel.
    let _ = unsafe { RedrawWindow(Some(frame), None, None, RDW_INVALIDATE | RDW_UPDATENOW | RDW_NOCHILDREN) };
    let (sb, det) = fm_with_win(frame, |w| (w.sidebar, w.details_pane)).unwrap_or_default();
    if !sb.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(sb), None, false) };
        let _ = unsafe { UpdateWindow(sb) };
    }
    if !det.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(det), None, false) };
        let _ = unsafe { UpdateWindow(det) };
    }
}

/// FmRgb: 0xRRGGBB to COLORREF (RGB macro: R in the low byte).
pub(crate) fn fm_rgb(rgb: u32) -> COLORREF {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    COLORREF(r | (g << 8) | (b << 16))
}

/// IFolderView2 of the tab's active view; None when the view is not ready.
pub(crate) fn fm_folder_view(t: &FmTab) -> Option<IFolderView2> {
    fm_current_view(t).and_then(|sv| sv.cast::<IFolderView2>().ok())
}

/// Tab parsing address (file path or shell:::{..}); None when the tab has no location yet.
pub(crate) fn fm_tab_path(w: &FmWin, index: i32) -> Option<String> {
    use windows::Win32::UI::Shell::{SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING};
    let t = w.tab.get(usize::try_from(index).ok()?)?;
    if t.cur.is_null() {
        return None;
    }
    // SAFETY: the tab pidl is valid; the string is freed with CoTaskMemFree.
    unsafe {
        let s = SHGetNameFromIDList(t.cur, SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let out = String::from_utf16_lossy(s.as_wide());
        windows::Win32::System::Com::CoTaskMemFree(Some(s.0 as *const std::ffi::c_void));
        (!out.is_empty()).then_some(out)
    }
}

pub(crate) fn reg_dword(root: HKEY, path: &str, name: &str) -> Option<u32> {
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

pub(crate) fn folder_view(w: &mut FmWin) -> Option<IFolderView2> {
    fm_active(w).and_then(|t| fm_current_view(t)).and_then(|v| v.cast::<IFolderView2>().ok())
}

/// Path of the active folder (file system); empty when it is not a file folder (Home, This PC).
pub(crate) fn cur_path(w: &mut FmWin) -> String {
    let Some(t) = fm_active(w) else { return String::new() };
    crate::files::state::pidl_to_path(t.cur).unwrap_or_default()
}

/// Put `s` on the clipboard as Unicode text.
pub(crate) fn clip_set(h: HWND, s: &str) -> bool {
    aether_core::clipboard::set_text(h, s)
}

/// File paths of the selected items (unquoted). Items without a path (virtual) are skipped.
/// Read the folder again (the file type filter changed).
pub(crate) fn refresh_view(w: &mut FmWin) {
    if let Some(v) = fm_active(w).and_then(|t| fm_current_view(t)) {
        // SAFETY: live shell view of this window.
        let _ = unsafe { v.Refresh() };
    }
}

pub(crate) fn selected_paths(w: &mut FmWin) -> Vec<String> {
    if let Some(found) = crate::files::asks::found(w.h) {
        return found.path.into_iter().collect();
    }
    let Some(fv) = folder_view(w) else { return Vec::new() };
    unsafe { fv.GetSelection(false) }.map(|a| paths_of(&a)).unwrap_or_default()
}

pub(crate) fn paths_of(arr: &IShellItemArray) -> Vec<String> {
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

/// Number of live windows in WINS.
pub(crate) fn fm_count() -> usize {
    WINS.borrow().len()
}

/// Module instance for CreateWindowExW (equivalent of GetModuleHandleW(nullptr)).
pub(crate) fn fm_hinstance() -> HINSTANCE {
    // SAFETY: a null name means the process's main module.
    match unsafe { GetModuleHandleW(PCWSTR::null()) } {
        Ok(m) => HINSTANCE(m.0),
        Err(_) => HINSTANCE(null_mut()),
    }
}

/// Text of a window (edit), cut at the first NUL.
pub(crate) fn fm_window_text(h: HWND) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: buf lives for the call; GetWindowTextW writes at most buf.len() units.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    let n = (n.max(0) as usize).min(buf.len());
    from_wide(&buf[..n])
}

/// Whether the `explorer.exe` process is running (process snapshot).
/// AetherRS registers its own `Shell_TrayWnd` class, so that window does not mean that Explorer runs.
pub(crate) fn explorer_process_running() -> bool {
    process_running("explorer.exe")
}

/// Whether a process named `exe` (case-insensitive) is running.
pub fn process_running(exe: &str) -> bool {
    aether_core::proc::process_running(exe)
}

/// Active view selection in view order, or the chosen result of a search that covers it.
pub(crate) fn selection(w: &mut FmWin) -> Option<IShellItemArray> {
    if let Some(found) = crate::files::asks::found(w.h) {
        let item = shell_item(Some(&found.path?), None)?;
        // SAFETY: an item made just now.
        return unsafe { windows::Win32::UI::Shell::SHCreateShellItemArrayFromShellItem(&item) }.ok();
    }
    let fv = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok())?;
    // SAFETY: active view owned by the UI thread.
    unsafe { fv.Items::<IShellItemArray>(_SVGIO(SVGIO_SELECTION.0 | SVGIO_FLAG_VIEWORDER.0)) }.ok()
}

fn fs_path(it: &IShellItem) -> Option<PathBuf> {
    // SAFETY: the GetDisplayName string is freed with CoTaskMemFree.
    unsafe {
        let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// File system paths of the selection (used by props.rs / services.rs).
pub(crate) fn selected(w: &mut FmWin) -> Vec<PathBuf> {
    selection_paths(w)
}

/// File system paths of all selected items (non-file items like This PC are skipped).
pub(crate) fn selection_paths(w: &mut FmWin) -> Vec<PathBuf> {
    let Some(arr) = selection(w) else { return Vec::new() };
    // SAFETY: array owned by the UI thread.
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    (0..n).filter_map(|i| unsafe { arr.GetItemAt(i) }.ok()).filter_map(|it| fs_path(&it)).collect()
}

/// The Windows dialog this process stands in for; 0 = normal File Explorer.
static DIALOG: AtomicIsize = AtomicIsize::new(0);

pub(crate) fn is_dialog() -> bool {
    dialog() != 0
}

pub(crate) fn dialog() -> isize {
    DIALOG.load(Ordering::Relaxed)
}

/// Returns the one before.
pub(crate) fn set_dialog(h: isize) -> isize {
    DIALOG.swap(h, Ordering::Relaxed)
}

pub(crate) fn pos_of(w: &FmWin, id: i32) -> Option<usize> {
    let n = w.tabs.n.max(0) as usize;
    (0..n.min(w.tab.len())).find(|&i| w.tabs.id[i] == id)
}

pub(crate) fn active_id(w: &FmWin) -> i32 {
    if w.tabs.active < 0 {
        return -1;
    }
    w.tabs.id[w.tabs.active as usize]
}

/// Tab positions (left, right) when the split view is visible (the active tab is part of the pair).
pub(crate) fn visible_pair(w: &FmWin) -> Option<(usize, usize)> {
    let (a, b) = w.split;
    if a < 0 || b < 0 {
        return None;
    }
    let act = active_id(w);
    if act != a && act != b {
        return None;
    }
    Some((pos_of(w, a)?, pos_of(w, b)?))
}

/// Left and right cards inside the content card `body`.
pub(crate) fn pane_rects(w: &FmWin, body: RECT) -> (RECT, RECT) {
    let dpi = dpi_of(w.h);
    let gap = px(8, dpi);
    let mid = (body.left + body.right) / 2;
    let l = RECT { left: body.left, top: body.top, right: mid - gap / 2, bottom: body.bottom };
    let r = RECT { left: mid + gap - gap / 2, top: body.top, right: body.right, bottom: body.bottom };
    (l, r)
}

/// Cleanly repaint the active `IShellView` (`DirectUIHWND`) once a window resize or splitter drag finishes,
/// clearing any stale/ghosted item pixels without triggering mid-drag black flashes.
pub(crate) fn fm_refresh_active_view(frame: HWND) {
    use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW};
    let views: Vec<HWND> = fm_with_win(frame, |w| {
        let mut out = Vec::new();
        if let Some((lp, rp)) = visible_pair(w) {
            for idx in [lp, rp] {
                if let Some(sv) = w.tab.get(idx).and_then(fm_current_view) {
                    if let Ok(vh) = unsafe { sv.GetWindow() } {
                        if !vh.0.is_null() {
                            out.push(vh);
                        }
                    }
                }
            }
        } else if let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) {
            if let Ok(vh) = unsafe { sv.GetWindow() } {
                if !vh.0.is_null() {
                    out.push(vh);
                }
            }
        }
        out
    })
    .unwrap_or_default();
    for vh in views {
        let _ = unsafe { RedrawWindow(Some(vh), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW) };
    }
}

pub(crate) unsafe fn bytes_to_cotask_pidl(bytes: &[u8]) -> *mut ITEMIDLIST {
    if bytes.len() < 2 {
        return std::ptr::null_mut();
    }
    let mem = CoTaskMemAlloc(bytes.len());
    if mem.is_null() {
        return std::ptr::null_mut();
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), mem as *mut u8, bytes.len());
    mem as *mut ITEMIDLIST
}

pub(crate) const OFF: (i32, i32) = (-1, -1);

/// The one folder that is selected (or focused when `require_selected == false`).
/// ZIP archives (`SFGAO_STREAM`) and `.lnk` shortcuts (`SFGAO_LINK`) are excluded.
pub(crate) fn selected_folder(sv: &IShellView, require_selected: bool) -> Option<windows::Win32::UI::Shell::IShellItem> {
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
pub(crate) fn ask_enter_folder_ex(frame: HWND, sv: &IShellView, require_selected: bool) -> bool {
    // SAFETY: a message to our own window.
    selected_folder(sv, require_selected).is_some()
        && unsafe { PostMessageW(Some(frame), crate::files::state::MSG_ENTER_FOLDER, WPARAM(0), LPARAM(0)) }.is_ok()
}

pub(crate) fn ask_enter_folder(frame: HWND, sv: &IShellView) -> bool {
    ask_enter_folder_ex(frame, sv, true)
}

pub(crate) fn shell_item(path: Option<&str>, pidl: Option<&[u8]>) -> Option<IShellItem> {
    // SAFETY: the PIDL copy is freed after the item is created.
    unsafe {
        if let Some(b) = pidl {
            let p = bytes_to_cotask_pidl(b);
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

/// WM_KILLFOCUS of a part of the window. When another part of the same window has the keyboard now, the frame goes; after
/// a menu or another program it is still where it was.
pub(crate) fn focus_left(h: HWND, wp: WPARAM) {
    use windows::Win32::UI::WindowsAndMessaging as WM;
    let to = HWND(wp.0 as *mut std::ffi::c_void);
    // SAFETY: plain window questions.
    if !to.0.is_null() && to != h && unsafe { WM::GetAncestor(to, WM::GA_ROOT) == WM::GetAncestor(h, WM::GA_ROOT) } {
        aether_core::walk::leave(h);
    }
}
