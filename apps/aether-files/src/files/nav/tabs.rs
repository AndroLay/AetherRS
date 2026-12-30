//! Makes, shows, moves, and closes tabs. Each tab is one Windows list (`IExplorerBrowser`).

use std::mem::zeroed;
use std::ptr::null_mut;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    EBO_ALWAYSNAVIGATE, EBO_NOBORDER, EBO_SHOWFRAMES, EXPLORER_BROWSER_OPTIONS, ExplorerBrowser, FOLDERSETTINGS,
    IExplorerBrowser, IExplorerBrowserEvents, ILClone, SBSP_ABSOLUTE,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows::core::Interface;

use crate::files::layout::{fm_body_rect, fm_focus_view, fm_layout};
use crate::files::nav::browse::fm_navigate_home;
use crate::files::nav::events::FmEvents;
use crate::files::nav::refresh::fm_refresh_chrome;
use crate::files::state::{FM_HISTMAX, FM_HIT_NONE, FmHit, FmTab, FmWin};
use crate::files::view::sort::fm_apply_sort;
use crate::files::win::{fm_active, fm_current_view, fm_status, fm_tab_path, free_pidl, OFF, pos_of};
use crate::fm_logic::{w12_tabs_add, w12_tabs_close, W12FM_MAXTABS, W12FmSort, W12Hist};

/// Empty tab (no IExplorerBrowser yet). POD fields are zeroed, then special fields are set.
pub(crate) fn fm_tab_empty() -> FmTab {
    // SAFETY: W12Hist and W12FmSort are POD (numbers without pointers); zero is valid.
    let mut hist: W12Hist = unsafe { zeroed() };
    hist.cur = -1;
    // SAFETY: see above.
    let mut sort: W12FmSort = unsafe { zeroed() };
    sort.col = -1;
    FmTab {
        eb: None,
        cookie: 0,
        title: [0u16; 128],
        cur: null_mut(),
        pending: null_mut(),
        pending_try: 0,
        hist,
        hpidl: [null_mut(); FM_HISTMAX],
        hist_pending: false,
        hist_from: 0,
        sort,
        searching: false,
        icon: -1,
        vs_init: String::new(),
        vs_pending: None,
        fill_w: -1,
        fill_extra: 0,
        filter: crate::files::view::filter::new_text(),
    }
}

/// Recreate each tab's `IExplorerBrowser` in-place after a live Dark <-> Light switch while
/// preserving every tab, its history, and its current folder. Windows 11's `DirectUIHWND` caches
/// its dark/light brush set at `IExplorerBrowser::Initialize`, so recreating the browser after
/// updating `SetPreferredAppMode` is the only reliable way to make live theme switches match 100%.
pub(crate) fn fm_recreate_views_for_theme(w: &mut FmWin) {
    let n = w.tabs.n.clamp(0, W12FM_MAXTABS as i32) as usize;
    let mut saved: Vec<(usize, *mut ITEMIDLIST)> = Vec::with_capacity(n);
    for pos in 0..n {
        let cur = if !w.tab[pos].cur.is_null() {
            unsafe { ILClone(w.tab[pos].cur) }
        } else {
            null_mut()
        };
        if let Some(eb) = w.tab[pos].eb.take() {
            let cookie = std::mem::replace(&mut w.tab[pos].cookie, 0);
            unsafe {
                if cookie != 0 {
                    let _ = eb.Unadvise(cookie);
                }
                let _ = eb.Destroy();
            }
        }
        saved.push((pos, cur));
    }
    for (pos, pidl) in saved {
        if fm_tab_init(w, pos) && !pidl.is_null() {
            w.tab[pos].hist_pending = true;
            if let Some(eb) = w.tab[pos].eb.clone() {
                let _ = unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE) };
            }
        }
        free_pidl(pidl);
    }
    fm_layout(w);
}

/// FmTabInit: create the IExplorerBrowser for the tab at position `pos`, then attach its events.
pub(crate) fn fm_tab_init(w: &mut FmWin, pos: usize) -> bool {
    if pos >= W12FM_MAXTABS {
        return false;
    }
    let eb: IExplorerBrowser = match unsafe {
        CoCreateInstance(&ExplorerBrowser, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    } {
        Ok(e) => e,
        Err(_) => return false,
    };
    // The Preview/Details pane site is set before Initialize (IExplorerPaneVisibility).
    crate::files::nav::site::panes_attach(&eb);
    let body = fm_body_rect(w);
    // FVM_AUTO: the folder picks its type's default view (This PC = drive tiles, Pictures = icons), like Explorer.
    // FVM_DETAILS used to be forced for every folder.
    let fs = FOLDERSETTINGS {
        ViewMode: crate::files::view::memory::FVM_AUTO_U32,
        // Column headers only in the Details view, like Explorer (they used to show in icon views too).
        fFlags: crate::files::view::memory::FWF_NOHEADERINALLVIEWS_U32,
    };
    // 2026-11-19: FVO_VISTALAYOUT (SysListView32, for pictures of our own) was tried and then removed: the user found it
    // ugly. The view is back to the built-in Windows 11 DirectUI ItemsView.
    // EBO_NOBORDER only counts when it is set before Initialize creates the view window.
    let _ = unsafe {
        eb.SetOptions(EXPLORER_BROWSER_OPTIONS(
            EBO_SHOWFRAMES.0 | EBO_NOBORDER.0 | EBO_ALWAYSNAVIGATE.0,
        ))
    };
    if unsafe { eb.Initialize(w.h, &body, Some(&fs as *const FOLDERSETTINGS)) }.is_err() {
        return false;
    }
    let id = w.tabs.id[pos];
    let events: IExplorerBrowserEvents = FmEvents {
        hwnd: w.h.0 as isize,
        id,
    }
    .into();
    // windows 0.61: Advise(psink) returns the cookie as Result<u32> (pdwCookie becomes the return value).
    let cookie: u32 = unsafe { eb.Advise(&events) }.unwrap_or(0);
    let t = &mut w.tab[pos];
    t.eb = Some(eb);
    t.cookie = cookie;
    true
}

/// Reparent an existing live `IExplorerBrowser` tab into another `aetherfiles` window in the same
/// process via `SetParent` and rebind its `IExplorerBrowserEvents` sink — zero folder reload,
/// preserving exact scroll position, selection, Back/Forward history, and active filter.
pub(crate) fn fm_tab_reparent_to(tab: &mut FmTab, dst_hwnd: HWND, new_tab_id: i32) -> bool {
    use windows::Win32::System::Ole::IOleWindow;
    use windows::Win32::UI::WindowsAndMessaging::SetParent;
    let Some(eb) = tab.eb.as_ref() else {
        return false;
    };
    let eb_hwnd = unsafe { eb.cast::<IOleWindow>().ok().and_then(|ow| ow.GetWindow().ok()) };
    let Some(eb_hwnd) = eb_hwnd.filter(|h| !h.0.is_null()) else {
        return false;
    };
    let old_cookie = std::mem::replace(&mut tab.cookie, 0);
    if old_cookie != 0 {
        let _ = unsafe { eb.Unadvise(old_cookie) };
    }
    if unsafe { SetParent(eb_hwnd, Some(dst_hwnd)) }.is_err() {
        return false;
    }
    let events: IExplorerBrowserEvents = FmEvents {
        hwnd: dst_hwnd.0 as isize,
        id: new_tab_id,
    }
    .into();
    tab.cookie = unsafe { eb.Advise(&events) }.unwrap_or(0);
    if let Some(sv) = fm_current_view(tab) {
        crate::files::asks::view_ready(&sv, dst_hwnd);
    }
    true
}

/// FmTabDestroy: Unadvise and Destroy the IExplorerBrowser, free the PIDL, then clear the tab.
pub(crate) fn fm_tab_destroy(t: &mut FmTab) {
    crate::files::view::memory::save(t); // this tab's last folder view
    if let Some(eb) = t.eb.take() {
        if t.cookie != 0 {
            let _ = unsafe { eb.Unadvise(t.cookie) };
        }
        let _ = unsafe { eb.Destroy() };
        crate::files::nav::site::panes_detach(&eb);
        // eb is released at the end of the block (drop replaces Release).
    }
    free_pidl(t.cur);
    free_pidl(t.pending);
    for p in t.hpidl.iter_mut() {
        free_pidl(*p);
        *p = null_mut();
    }
    *t = fm_tab_empty();
}

/// FmNoHit: no target.
pub(crate) fn fm_no_hit() -> FmHit {
    FmHit { kind: FM_HIT_NONE, index: -1 }
}

/// FmMoveTab: move a tab entry from `from` to `to`. Same order as memmove in C.
/// FmTab is not Copy (it holds an IExplorerBrowser), so rotate is used instead of copies.
pub(crate) fn fm_move_tab(w: &mut FmWin, from: i32, to: i32) {
    let n = w.tabs.n;
    if from == to || from < 0 || to < 0 || from >= n || to >= n {
        return;
    }
    let (a, b) = (from as usize, to as usize);
    if a < b {
        w.tab[a..=b].rotate_left(1);
    } else {
        w.tab[b..=a].rotate_right(1);
    }
}

pub(crate) fn fm_activate_tab(w: &mut FmWin) {
    crate::files::search::results::close(w);
    fm_layout(w);
    fm_refresh_chrome(w);
    fm_apply_sort(w);
    if let Some(t) = fm_active(w) {
        if t.eb.is_some() {
            fm_focus_view(t);
        }
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

pub(crate) fn fm_new_tab(w: &mut FmWin) {
    let id = w12_tabs_add(&mut w.tabs, false);
    if id < 0 {
        fm_status(w, "Maximum number of tabs reached", true);
        return;
    }
    let pos = usize::try_from(w.tabs.active).unwrap_or(0);
    if !fm_tab_init(w, pos) {
        // Not zeroed: an empty tab has hist.cur = -1 and sort.col = -1.
        if let Some(slot) = w.tab.get_mut(pos) {
            *slot = fm_tab_empty();
        }
        let _ = w12_tabs_close(&mut w.tabs, pos as i32);
        fm_status(w, "The new tab could not be created", true);
        fm_activate_tab(w);
        return;
    }
    fm_navigate_home(w);
    fm_activate_tab(w);
}

thread_local! {
    /// Locations of closed tabs (newest last), for "Reopen closed tab" (Ctrl+Shift+T).
    static CLOSED_TABS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A new tab that opens `path` right away.
pub(crate) fn fm_new_tab_at(w: &mut FmWin, path: &str) {
    let before = w.tabs.n;
    fm_new_tab(w);
    if w.tabs.n > before {
        crate::files::nav::browse::fm_navigate_to(w, path, false);
    }
}

/// Whether a tab was closed that can come back.
pub(crate) fn can_reopen() -> bool {
    CLOSED_TABS.with(|c| !c.borrow().is_empty())
}

/// Ctrl+Shift+T / tab menu: reopen the last closed tab.
pub(crate) fn fm_reopen_closed_tab(w: &mut FmWin) {
    match CLOSED_TABS.with(|c| c.borrow_mut().pop()) {
        Some(p) => fm_new_tab_at(w, &p),
        None => fm_status(w, "No recently closed tabs", false),
    }
}

pub(crate) fn fm_close_tab(w: &mut FmWin, index: i32) {
    let n = w.tabs.n;
    if index < 0 || index >= n {
        return;
    }
    on_close(w, index);
    if let Some(p) = fm_tab_path(w, index) {
        CLOSED_TABS.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() >= 20 {
                c.remove(0);
            }
            c.push(p);
        });
    }
    if n == 1 {
        // Last tab: close like the window's own X, after this call lets go of the window state. Destroying it
        // here would skip saving the tabs and the window position.
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(w.h),
                windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            )
        };
        return;
    }
    let idx = index as usize;
    let last = (n - 1) as usize;
    if let Some(t) = w.tab.get_mut(idx) {
        fm_tab_destroy(t);
    }
    if idx < last && last < w.tab.len() {
        // Shift the right tabs left; the destroyed tab moves to the last slot.
        w.tab[idx..=last].rotate_left(1);
    }
    if let Some(slot) = w.tab.get_mut(last) {
        *slot = fm_tab_empty();
    }
    let _ = w12_tabs_close(&mut w.tabs, index);
    w.hot = fm_no_hit();
    w.press = fm_no_hit();
    if w.tabs.n == 0 {
        // The last tab was closed: the window closes too, and w must not be used anymore.
        let _ = unsafe { DestroyWindow(w.h) };
        return;
    }
    fm_activate_tab(w);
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
        crate::files::view::filter::reload(t);
    }
}

/// Cancel any in-progress tab drag cleanly (`WM_CAPTURECHANGED` / `Esc`).
pub(crate) fn fm_cancel_tab_drag(w: &mut FmWin) {
    w.press = fm_no_hit();
    w.dragging = false;
    w.drag_tab = -1;
    w.tab_drag = None;
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Start the ~120 ms smooth neighbor-slide timer for tab reordering.
pub(crate) fn fm_start_tab_anim(w: &mut FmWin) {
    if !w.tab_anim_on {
        w.tab_anim_on = true;
        w.tab_slide_tick = std::time::Instant::now();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(
                Some(w.h),
                crate::files::state::FM_TIMER_TAB_ANIM,
                16,
                None,
            );
        }
    }
}

/// Advance smooth (~120 ms) neighbor tab slide offsets; kills timer at 0.0% idle CPU when settled.
pub(crate) fn fm_tick_tab_anim(w: &mut FmWin) {
    let now = std::time::Instant::now();
    let dt = now.duration_since(w.tab_slide_tick).as_secs_f32().clamp(0.001, 0.05);
    w.tab_slide_tick = now;
    let factor = (-dt * 24.0).exp();
    let mut any = false;
    for off in &mut w.tab_slide {
        *off *= factor;
        if off.abs() < 0.5 {
            *off = 0.0;
        } else {
            any = true;
        }
    }
    if !any {
        w.tab_anim_on = false;
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(w.h),
                crate::files::state::FM_TIMER_TAB_ANIM,
            );
        }
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}
