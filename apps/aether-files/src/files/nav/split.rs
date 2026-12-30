//! Dolphin-style split view: F3 splits the window into two side-by-side panes.
//!
//! Model: two paired tabs (`FmWin::split` = left and right tab ids). While the active tab is one of
//! the pair, both are shown side by side; the active pane is marked by an accent line above it and drives
//! the address, breadcrumb, history, and command bar. Clicking in the other pane makes it active.
//! Shift+F5 / Shift+F6 copy / move the selection to the other pane's folder (IFileOperation, the Windows progress
//! dialog). Drag and drop between panes uses DefView's built-in OLE drag-drop.

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, IsChild, GA_ROOT, MSG};

use crate::files::win::{active_id, fm_active, fm_status, fm_with_win, OFF, pos_of, visible_pair};
use crate::files::state::FmWin;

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
        let path = if right_active { crate::files::win::fm_tab_path(w, rp as i32) } else { None };
        let left_id = w.split.0;
        w.split = OFF;
        crate::files::nav::tabs::fm_close_tab(w, rp as i32);
        if let Some(lp) = pos_of(w, left_id) {
            w.tabs.active = lp as i32;
        }
        if let Some(p) = path {
            crate::files::nav::browse::fm_navigate_to(w, &p, false);
        }
        crate::files::nav::tabs::fm_activate_tab(w);
        fm_status(w, "", false);
        let _ = lp;
        return;
    }
    let left = active_id(w);
    let path = crate::files::win::fm_tab_path(w, w.tabs.active);
    // New tab at the end (same as Ctrl+T), without a navigation tree from the start: the pane state is queried on
    // the first navigation, so the pane does not need a reload.
    let id = crate::fm_logic::w12_tabs_add(&mut w.tabs, false);
    if id < 0 {
        fm_status(w, "Maximum number of tabs reached", true);
        return;
    }
    let pos = w.tabs.active as usize;
    if !crate::files::nav::tabs::fm_tab_init(w, pos) {
        w.tab[pos] = crate::files::nav::tabs::fm_tab_empty();
        let _ = crate::fm_logic::w12_tabs_close(&mut w.tabs, pos as i32);
        fm_status(w, "Could not create the second pane", true);
        crate::files::nav::tabs::fm_activate_tab(w);
        return;
    }
    w.tab[pos].filter.no_nav.store(true, std::sync::atomic::Ordering::Relaxed);
    w.split = (left, id);
    let ok = path.map(|p| crate::files::nav::browse::fm_navigate_to(w, &p, false)).unwrap_or(false);
    if !ok {
        crate::files::nav::browse::fm_navigate_home(w);
    }
    crate::files::nav::tabs::fm_activate_tab(w);
    fm_status(w, "Split view · Ctrl+Shift+S to close · Shift+F5 copy / Shift+F6 move to the other pane", false);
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
        crate::files::nav::refresh::fm_refresh_chrome(w);
        crate::files::view::sort::fm_apply_sort(w);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
        }
    });
}

/// Tab key in split view: switch to the other pane (Dolphin). `false` = not split, normal Tab.
pub(crate) fn switch_pane(w: &mut FmWin) -> bool {
    let Some((lp, rp)) = visible_pair(w) else { return false };
    w.tabs.active = if w.tabs.active as usize == lp { rp } else { lp } as i32;
    crate::files::nav::refresh::fm_refresh_chrome(w);
    crate::files::view::sort::fm_apply_sort(w);
    if let Some(t) = fm_active(w) {
        crate::files::layout::fm_focus_view(t);
    }
    // SAFETY: window owned by this thread.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
    true
}
