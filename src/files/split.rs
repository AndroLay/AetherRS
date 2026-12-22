//! Dolphin-style split view (2026-11-26): F3 splits the window into two side-by-side panes.
//!
//! Model: two paired tabs (`FmWin::split` = left and right tab ids). While the active tab is one of
//! the pair, both are shown side by side; the active pane is marked by an accent line above it and drives
//! the address, breadcrumb, history, and command bar. Clicking in the other pane makes it active.
//! Shift+F5 / Shift+F6 copy / move the selection to the other pane's folder (IFileOperation, the Windows progress
//! dialog). Drag and drop between panes uses DefView's built-in OLE drag-drop.

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFolderView2, IShellItem, IShellItemArray, SHCreateItemFromIDList, FOF_ALLOWUNDO,
    FOF_NOCONFIRMMKDIR,
};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, IsChild, GA_ROOT, MSG};
use windows::Win32::Foundation::COLORREF;

use crate::files::app::{dpi_of, fm_active, fm_current_view, fm_layout, fm_status, fm_with_win, px};
use crate::files::state::FmWin;

const OFF: (i32, i32) = (-1, -1);

fn pos_of(w: &FmWin, id: i32) -> Option<usize> {
    let n = w.tabs.n.max(0) as usize;
    (0..n.min(w.tab.len())).find(|&i| w.tabs.id[i] == id)
}

fn active_id(w: &FmWin) -> i32 {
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

/// Left and right pane boxes inside `body`, plus the height of the marker line above them.
pub(crate) fn pane_rects(w: &FmWin, body: RECT) -> (RECT, RECT, i32) {
    let dpi = dpi_of(w.h);
    let gap = px(6, dpi);
    let strip = px(2, dpi);
    let mid = (body.left + body.right) / 2;
    let l = RECT { left: body.left, top: body.top + strip, right: mid - gap / 2, bottom: body.bottom };
    let r = RECT { left: mid + gap - gap / 2, top: body.top + strip, right: body.right, bottom: body.bottom };
    (l, r, strip)
}

/// Ctrl+Shift+S: open or close the split view.
pub(crate) fn toggle(w: &mut FmWin) {
    if let Some((lp, rp)) = visible_pair(w) {
        // Close the right pane (without the navigation tree). If the right pane is active, the left pane moves to
        // its folder, so the result matches Dolphin (the remaining active pane) without reloading a pane.
        // Same folder in both panes: no navigation needed (the left pane view stays intact).
        let same = !w.tab[lp].cur.is_null()
            && !w.tab[rp].cur.is_null()
            // SAFETY: both are absolute PIDLs owned by the tabs.
            && unsafe { windows::Win32::UI::Shell::ILIsEqual(w.tab[lp].cur, w.tab[rp].cur) }.as_bool();
        let right_active = w.tabs.active as usize == rp && !same;
        let path = if right_active { crate::files::bar::fm_tab_path(w, rp as i32) } else { None };
        let left_id = w.split.0;
        w.split = OFF;
        crate::files::bar::fm_close_tab(w, rp as i32);
        if let Some(lp) = pos_of(w, left_id) {
            w.tabs.active = lp as i32;
        }
        if let Some(p) = path {
            crate::files::app::fm_navigate_to(w, &p, false);
        }
        crate::files::bar::fm_activate_tab(w);
        fm_status(w, "", false);
        let _ = lp;
        return;
    }
    let left = active_id(w);
    let path = crate::files::bar::fm_tab_path(w, w.tabs.active);
    // New tab at the end (same as Ctrl+T), without a navigation tree from the start: the pane state is queried on
    // the first navigation, so the pane does not need a reload.
    let id = crate::fm_logic::w12_tabs_add(&mut w.tabs, false);
    if id < 0 {
        fm_status(w, "Maximum number of tabs reached", true);
        return;
    }
    let pos = w.tabs.active as usize;
    if !crate::files::app::fm_tab_init(w, pos) {
        w.tab[pos] = crate::files::app::fm_tab_empty();
        let _ = crate::fm_logic::w12_tabs_close(&mut w.tabs, pos as i32);
        fm_status(w, "Could not create the second pane", true);
        crate::files::bar::fm_activate_tab(w);
        return;
    }
    w.tab[pos].filter.no_nav.store(true, std::sync::atomic::Ordering::Relaxed);
    w.split = (left, id);
    let ok = path.map(|p| crate::files::app::fm_navigate_to(w, &p, false)).unwrap_or(false);
    if !ok {
        crate::files::bar::fm_navigate_home(w);
    }
    crate::files::bar::fm_activate_tab(w);
    fm_status(w, "Split view · Ctrl+Shift+S to close · Shift+F5 copy / Shift+F6 move to the other pane", false);
}

/// Called before tab `index` closes: the pair dissolves when either one is closed.
pub(crate) fn on_close(w: &mut FmWin, index: i32) {
    if index < 0 || index >= w.tabs.n {
        return;
    }
    let id = w.tabs.id[index as usize];
    if w.split.0 == id || w.split.1 == id {
        let partner = if w.split.0 == id { w.split.1 } else { w.split.0 };
        w.split = OFF;
        if let Some(p) = pos_of(w, partner) {
            restore_nav(&mut w.tab[p]);
        }
    }
}

/// The tab that was the second pane gets its navigation tree back.
fn restore_nav(t: &mut crate::files::state::FmTab) {
    use std::sync::atomic::Ordering;
    if t.filter.no_nav.swap(false, Ordering::Relaxed) {
        crate::files::filter::reload(t);
    }
}

fn pane_hwnd(w: &FmWin, pos: usize) -> Option<HWND> {
    let eb = w.tab.get(pos)?.eb.as_ref()?;
    // SAFETY: IOleWindow owned by the tab's ExplorerBrowser.
    unsafe { eb.cast::<IOleWindow>().ok()?.GetWindow().ok() }
}

/// Message pump: a mouse button in the inactive pane makes it active (the message is still forwarded).
pub(crate) fn route_mouse(msg: &MSG) {
    // WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_MBUTTONDOWN
    if !matches!(msg.message, 0x0201 | 0x0204 | 0x0207) {
        return;
    }
    // SAFETY: GetAncestor/IsChild only read window relationships.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    fm_with_win(root, |w| {
        let Some((lp, rp)) = visible_pair(w) else { return };
        let other = if w.tabs.active as usize == lp { rp } else { lp };
        let Some(ph) = pane_hwnd(w, other) else { return };
        let inside = msg.hwnd == ph || unsafe { IsChild(ph, msg.hwnd) }.as_bool();
        if !inside {
            return;
        }
        w.tabs.active = other as i32;
        crate::files::app::fm_refresh_chrome(w);
        crate::files::bar::fm_apply_sort(w);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
        }
    });
}

/// Tab key in split view: switch to the other pane (Dolphin). `false` = not split, normal Tab.
pub(crate) fn switch_pane(w: &mut FmWin) -> bool {
    let Some((lp, rp)) = visible_pair(w) else { return false };
    w.tabs.active = if w.tabs.active as usize == lp { rp } else { lp } as i32;
    crate::files::app::fm_refresh_chrome(w);
    crate::files::bar::fm_apply_sort(w);
    if let Some(t) = fm_active(w) {
        crate::files::app::fm_focus_view(t);
    }
    // SAFETY: window owned by this thread.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
    true
}

/// Shift+F5 (copy) / Shift+F6 (move): the active pane's selection to the other pane's folder.
pub(crate) fn transfer(w: &mut FmWin, mv: bool) {
    let Some((lp, rp)) = visible_pair(w) else {
        fm_status(w, "Open the split view (Ctrl+Shift+S) first", true);
        return;
    };
    let other = if w.tabs.active as usize == lp { rp } else { lp };
    let dest_pidl = w.tab[other].cur;
    if dest_pidl.is_null() {
        return;
    }
    let sel: Option<IShellItemArray> = fm_active(w)
        .and_then(|t| fm_current_view(t))
        .and_then(|sv| sv.cast::<IFolderView2>().ok())
        // SAFETY: active view; GetSelection(false) = selected items only.
        .and_then(|fv| unsafe { fv.GetSelection(false) }.ok());
    let n = sel.as_ref().and_then(|a| unsafe { a.GetCount() }.ok()).unwrap_or(0);
    let Some(sel) = sel.filter(|_| n > 0) else {
        fm_status(w, "Select files or folders first", true);
        return;
    };
    let src_paths = crate::files::ops::selected(w);
    let mut dst_buf = [0u16; 260];
    let dst_dir = if unsafe { windows::Win32::UI::Shell::SHGetPathFromIDListW(dest_pidl, &mut dst_buf) }.as_bool() {
        let len = dst_buf.iter().position(|&c| c == 0).unwrap_or(dst_buf.len());
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&dst_buf[..len])))
    } else {
        None
    };
    let expected_pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = dst_dir
        .as_ref()
        .map(|d| {
            src_paths
                .iter()
                .filter_map(|s| Some((s.clone(), d.join(s.file_name()?))))
                .collect()
        })
        .unwrap_or_default();

    // SAFETY: COM on the UI thread (STA); the progress dialog is owned by this window.
    let res = unsafe {
        (|| -> windows::core::Result<bool> {
            let dest: IShellItem = SHCreateItemFromIDList(dest_pidl)?;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOwnerWindow(w.h)?;
            op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR)?;
            if mv {
                op.MoveItems(&sel, &dest)?;
            } else {
                op.CopyItems(&sel, &dest)?;
            }
            op.PerformOperations()?;
            Ok(op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false))
        })()
    };
    // The progress/conflict dialog takes focus: return it to the view so the next arrow/Shift+F5 works.
    if let Some(t) = fm_active(w) {
        crate::files::app::fm_focus_view(t);
    }
    let verb = if mv { "moved" } else { "copied" };
    match res {
        Ok(true) => fm_status(w, "Canceled", false),
        Ok(false) => {
            let done_pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> =
                expected_pairs.into_iter().filter(|(_, d)| d.exists()).collect();
            if !done_pairs.is_empty() {
                crate::files::ops::record_transfer(mv, done_pairs);
            }
            fm_status(w, &format!("{n} item(s) {verb} to the other pane"), false);
        }
        Err(e) => fm_status(w, &format!("Failed: {}", e.message()), true),
    }
}

/// Draw the gap between panes and the accent line above the active pane.
pub(crate) fn paint(w: &FmWin, dc: HDC, bg: COLORREF, line: COLORREF, accent: COLORREF) {
    let Some((lp, _)) = visible_pair(w) else { return };
    let body = crate::files::chrome::body_rect(w);
    let (l, r, strip) = pane_rects(w, body);
    let fill = |rc: RECT, c: COLORREF| {
        // SAFETY: temporary brush deleted after use.
        unsafe {
            let b = CreateSolidBrush(c);
            FillRect(dc, &rc, b);
            let _ = DeleteObject(b.into());
        }
    };
    fill(RECT { left: body.left, top: body.top, right: body.right, bottom: body.top + strip }, bg);
    fill(RECT { left: l.right, top: body.top, right: r.left, bottom: body.bottom }, bg);
    let mid = (l.right + r.left) / 2;
    fill(RECT { left: mid, top: body.top, right: mid + 1, bottom: body.bottom }, line);
    let act = if w.tabs.active as usize == lp { l } else { r };
    fill(RECT { left: act.left, top: body.top, right: act.right, bottom: body.top + strip }, accent);
}
