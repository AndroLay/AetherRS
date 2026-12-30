//! Window helpers, layout, tabs and navigation. The entry point and message loop are in frame.rs, the window procedures in wndproc.rs.
//! Note: MulDiv and the lstrcpynW/lstrcatW string helpers are replaced by local functions to avoid extra crate features.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows::core::{Interface, Ref, PCWSTR};
use windows::Win32::Foundation::{
    HWND, LPARAM, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IBindCtx, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ExplorerBrowser, IExplorerBrowser, IExplorerBrowserEvents, IExplorerBrowserEvents_Impl, IShellView, ILClone, ILFindLastID, ILRemoveLastID, SHGetFileInfoW, SHGetNameFromIDList,
    EBO_ALWAYSNAVIGATE, EBO_NOBORDER, EBO_SHOWFRAMES, EXPLORER_BROWSER_OPTIONS, FOLDERSETTINGS,
    FVM_DETAILS, SBSP_ABSOLUTE, SHFILEINFOW, SHGFI_FLAGS, SHGFI_ICON, SHGFI_PIDL, SHGFI_SMALLICON, SHGFI_SYSICONINDEX,
    SIGDN_DESKTOPABSOLUTEEDITING, SIGDN_NORMALDISPLAY, SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_SELECT,
    SVUIA_ACTIVATE_FOCUS, SVUIA_ACTIVATE_NOFOCUS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, MoveWindow, SendMessageW, SetWindowTextW, ShowWindow, HICON, ICON_SMALL, SW_SHOWNORMAL, WM_SETICON, };

use crate::fm_logic::{
    w12_fm_normalize_address, W12FmSort, W12Hist, W12FM_MAXTABS,
};
use crate::files::state::{
    FmTab, FmWin, FM_HISTMAX, FM_SEARCH_PATH,
};
use crate::files::bar::{
    fm_hist_record, fm_refresh_selection, };
use crate::files::search_ui::fm_update_cue;
use crate::files::win::{
    cat_wide, copy_wide, fm_active, fm_current_view, fm_status, fm_win_rc, fm_with_win, free_pidl, pwstr_vec, px, rect0,
    tab_pos, wide_z, wlen,
};

// ---- small helpers ----

// ---- window access  ----

/// UIActivate(SVUIA_ACTIVATE_FOCUS) on the active tab's view.
pub(crate) fn fm_focus_view(t: &mut FmTab) {
    if let Some(sv) = fm_current_view(t) {
        // SAFETY: the view is alive; Search Results or This PC may cover it.
        if unsafe { sv.GetWindow() }.is_ok_and(|h| crate::files::search_view::focus(h) || crate::files::thispc::focus(h)) {
            return;
        }
        // SVUIA_STATUS is i32-based; UIActivate takes u32 (value 2 is the same).
        let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32) };
    }
}

// ---- layout ----

/// Tab content area below the bar.
/// Since 2026-11-18: between the top bar and the bottom status bar (chrome::body_rect).
fn fm_body_rect(w: &FmWin) -> RECT {
    crate::files::chrome::body_rect(w)
}

/// Cleanly repaint the active `IShellView` (`DirectUIHWND`) once a window resize or splitter drag finishes,
/// clearing any stale/ghosted item pixels without triggering mid-drag black flashes.
pub(crate) fn fm_refresh_active_view(frame: HWND) {
    use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW};
    let views: Vec<HWND> = fm_with_win(frame, |w| {
        let mut out = Vec::new();
        if let Some((lp, rp)) = crate::files::win::visible_pair(w) {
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

pub(crate) fn fm_layout(w: &mut FmWin) {
    // The EDIT boxes sit inside the rounded boxes drawn by chrome.rs.
    let g = crate::files::chrome::geo(w);
    let ar = crate::files::chrome::edit_rect(&g, &crate::files::chrome::addr_box(&g), 8);
    let sr = crate::files::chrome::edit_rect(&g, &crate::files::chrome::search_box(&g), 34);
    unsafe {
        let _ = MoveWindow(w.addr, ar.left, ar.top, ar.right - ar.left, ar.bottom - ar.top, false);
        let _ = MoveWindow(w.search, sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top, false);
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
    let mut body = fm_body_rect(w);
    let body_h = (body.bottom - body.top).max(0);
    if crate::files::win::is_dialog() {
        crate::files::picker::layout(g.cw, body.bottom, px(crate::files::picker::BAR_DIP, g.dpi));
    }
    // Left Windows-Explorer-style expandable sidebar with Dolphin disk bars (stops above F4 terminal!)
    let sb_min = px(crate::files::sidebar::SIDEBAR_MIN_WIN_DIP, g.dpi);
    let sb_w = if !w.sidebar.0.is_null() && g.cw >= sb_min {
        px(w.sidebar_w, g.dpi).min((g.cw / 2).max(px(152, g.dpi)))
    } else {
        0
    };
    if !w.sidebar.0.is_null() {
        unsafe {
            if sb_w > 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    w.sidebar,
                    None,
                    0,
                    body.top,
                    sb_w,
                    body_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOCOPYBITS,
                );
                let _ = ShowWindow(w.sidebar, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            } else {
                let _ = ShowWindow(w.sidebar, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
        }
    }
    body.left += sb_w;
    w.side_px = sb_w;

    // Right Details & Live Preview pane (stops above F4 terminal; SWP_NOCOPYBITS prevents white drag flash)
    let det_on = crate::files::extras::pane_on(true) || crate::files::extras::pane_on(false);
    let det_min = px(crate::files::details::DETAILS_MIN_WIN_DIP, g.dpi);
    let det_w = if !w.details_pane.0.is_null() && det_on && g.cw >= det_min {
        px(w.details_w, g.dpi).min(((g.cw - sb_w) / 2).max(px(180, g.dpi)))
    } else {
        0
    };
    if !w.details_pane.0.is_null() {
        unsafe {
            if det_w > 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    w.details_pane,
                    None,
                    (g.cw - det_w).max(body.left),
                    body.top,
                    det_w,
                    body_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOCOPYBITS,
                );
                let _ = ShowWindow(w.details_pane, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            } else {
                let _ = ShowWindow(w.details_pane, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
        }
    }
    w.det_px = det_w;
    let card = crate::files::chrome::card_rect(w);
    let view = crate::files::chrome::card_inner(w, &card);

    let active = w.tabs.active;
    // Split view (Ctrl+Shift+S): the tab pair is shown side by side.
    let pair = crate::files::win::visible_pair(w);
    let (lc, rc) = crate::files::win::pane_rects(w, card);
    let (lr, rr) = (crate::files::chrome::card_inner(w, &lc), crate::files::chrome::card_inner(w, &rc));
    let thispc_covered = crate::files::thispc::layout(w, view);
    let search_covered = crate::files::search_view::layout(w, view);
    let covered = search_covered || thispc_covered;
    for (i, t) in w.tab.iter_mut().enumerate() {
        if let Some(eb) = &t.eb {
            let r = match pair {
                Some((l, _)) if i == l => lr,
                Some((_, r)) if i == r => rr,
                _ if i as i32 == active && !covered => view,
                _ => rect0(),
            };
            let _ = unsafe { eb.SetRect(None, r) };
        }
    }
    crate::files::extras::term_layout(w);
    // Details columns adapt to the new width (deferred so it does not repeat while dragging a resize)
    crate::files::view::memory::fill_soon(w.h);
}

// ---- title, address, and icon  ----

/// FmRefreshChrome: address (edit), small icon, and window title follow the active tab.
pub(crate) fn fm_refresh_chrome(w: &mut FmWin) {
    let h = w.h;
    let (cur, title) = match fm_active(w) {
        Some(t) => (t.cur, t.title),
        None => return,
    };
    if !cur.is_null() {
        // Address: SIGDN_DESKTOPABSOLUTEEDITING, then free the Shell memory.
        if let Ok(name) = unsafe { SHGetNameFromIDList(cur, SIGDN_DESKTOPABSOLUTEEDITING) } {
            let mut b = unsafe { pwstr_vec(name.0) };
            b.push(0);
            let _ = unsafe { SetWindowTextW(w.addr, crate::wide::pcw(&b)) };
            unsafe { CoTaskMemFree(Some(name.0 as *const c_void)) };
        }
        // Small folder icon: WM_SETICON returns the old icon, which must be DestroyIcon'd.
        let mut sfi: SHFILEINFOW = unsafe { zeroed() }; // SAFETY: C POD struct; zero is a valid value.
        let flags = SHGFI_FLAGS(SHGFI_PIDL.0 | SHGFI_ICON.0 | SHGFI_SMALLICON.0);
        unsafe {
            SHGetFileInfoW(
                PCWSTR(cur as *const u16),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                size_of::<SHFILEINFOW>() as u32,
                flags,
            );
        }
        if !sfi.hIcon.0.is_null() {
            let prev = unsafe {
                SendMessageW(
                    h,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(sfi.hIcon.0 as isize)),
                )
            };
            if prev.0 != 0 {
                let _ = unsafe { DestroyIcon(HICON(prev.0 as *mut c_void)) };
            }
        }
    }
    // Title: "File Explorer", or "<tab title> - File Explorer" (like Windows Explorer).
    let mut buf = [0u16; 256];
    copy_wide(&mut buf, &wide_z("File Explorer"));
    if title[0] != 0 {
        let mut t = [0u16; 128];
        copy_wide(&mut t, &title);
        copy_wide(&mut buf, &t);
        cat_wide(&mut buf, &wide_z(" - File Explorer"));
    }
    let _ = unsafe { SetWindowTextW(h, crate::wide::pcw(&buf)) };
    fm_update_cue(w);
    crate::files::chrome::crumbs_refresh(w);
    crate::files::extras::term_follow(w);
    fm_refresh_selection(w);
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

// ---- IExplorerBrowserEvents (per-tab navigation and view callbacks) ----

/// Event receiver for one tab. Stores the HWND as isize and the tab id (not a pointer to FmWin).
#[windows::core::implement(IExplorerBrowserEvents)]
struct FmEvents {
    hwnd: isize,
    id: i32,
}

impl IExplorerBrowserEvents_Impl for FmEvents_Impl {
    fn OnNavigationPending(&self, pidlfolder: *const ITEMIDLIST) -> windows::core::Result<()> {
        // Per-folder views: save the folder being left, prepare the destination folder's mode (saved or its folder
        // type's default) before its new view is created.
        let h = HWND(self.hwnd as *mut c_void);
        if let Some(rc) = fm_win_rc(h) {
            if let Ok(mut guard) = rc.try_borrow_mut() {
                let w = &mut *guard;
                if let Some(pos) = tab_pos(w, self.id) {
                    let t = &mut w.tab[pos];
                    // The Dolphin-style filter applies to this folder only: changing folders clears the filter.
                    if crate::files::view::filter::active(t)
                        && (t.cur.is_null() || !unsafe { windows::Win32::UI::Shell::ILIsEqual(t.cur, pidlfolder) }.as_bool())
                    {
                        crate::files::view::filter::clear_silent(t);
                        if pos as i32 == w.tabs.active {
                            let e = crate::wide::to_wide_z("");
                            let _ = unsafe { SetWindowTextW(w.search, crate::wide::pcw(&e)) };
                            fm_status(w, "", false);
                        }
                    }
                    let t = &mut w.tab[pos];
                    crate::files::view::memory::save(t);
                    let saved = crate::files::view::filter::take_keep(&t.filter)
                        .or_else(|| crate::files::view::memory::key_of_pidl(pidlfolder).and_then(|k| crate::files::view::memory::load(&k)));
                    let mode = if t.filter.flat_pending.load(std::sync::atomic::Ordering::Relaxed) {
                        // Flat view (flat.rs): the search folder picks Content mode when left automatic.
                        FVM_DETAILS.0 as u32
                    } else {
                        saved
                            .as_deref()
                            .and_then(crate::files::view::memory::saved_mode)
                            .unwrap_or(crate::files::view::memory::FVM_AUTO_U32)
                    };
                    t.vs_pending = saved;
                    let eb_opt = t.eb.clone();
                    drop(guard);
                    if let Some(eb) = eb_opt {
                        let fs = FOLDERSETTINGS {
                            ViewMode: mode,
                            fFlags: crate::files::view::memory::FWF_NOHEADERINALLVIEWS_U32 | crate::files::view::options::checks_flag(),
                        };
                        let _ = unsafe { eb.SetFolderSettings(&fs) };
                    }
                }
            }
        }
        Ok(())
    }

    fn OnViewCreated(&self, psv: Ref<'_, IShellView>) -> windows::core::Result<()> {
        if let Some(sv) = psv.as_ref() {
            let h = HWND(self.hwnd as *mut c_void);
            let pending_vs = fm_with_win(h, |w| {
                tab_pos(w, self.id).and_then(|pos| w.tab[pos].vs_pending.take())
            })
            .flatten();
            if let Some(s) = pending_vs {
                crate::files::view::memory::apply(sv, &s);
            }
            // FOLDERSETTINGS.fFlags is ignored by IExplorerBrowser for the header; set it directly on the view
            // so column headers only appear in Details (like Explorer).
            if let Ok(fv2) = sv.cast::<windows::Win32::UI::Shell::IFolderView2>() {
                let f = crate::files::view::memory::FWF_NOHEADERINALLVIEWS_U32;
                let _ = unsafe { fv2.SetCurrentFolderFlags(f, f) };
                // Check box selection mode (Ctrl+Shift+Space / AetherRS Settings).
                crate::files::view::options::apply_checks(&fv2, crate::files::view::options::checks_on());
            }
            crate::files::ctxmenu::attach(sv, h);
            let is_active_tab = fm_with_win(h, |w| {
                tab_pos(w, self.id).is_some_and(|pos| pos as i32 == w.tabs.active)
            })
            .unwrap_or(true);
            if !is_active_tab {
                let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_NOFOCUS.0 as u32) };
            } else if let Some(th) = crate::files::extras::term_wants_focus(h) {
                let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_NOFOCUS.0 as u32) };
                if unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } != th {
                    let _ = unsafe { SetFocus(Some(th)) };
                }
            } else {
                let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32) };
            }
        }
        Ok(())
    }

    fn OnNavigationComplete(&self, pidlfolder: *const ITEMIDLIST) -> windows::core::Result<()> {
        let h = HWND(self.hwnd as *mut c_void);
        if let Some(rc) = fm_win_rc(h) {
            if let Ok(mut guard) = rc.try_borrow_mut() {
                let w = &mut *guard;
                let flat = tab_pos(w, self.id).is_some_and(|pos| crate::files::flat::on_navigated(&w.tab[pos]));
                fm_tab_navigated(w, self.id, pidlfolder);
                if let Some(sv) = tab_pos(w, self.id).and_then(|pos| fm_current_view(&w.tab[pos])) {
                    crate::files::ctxmenu::attach(&sv, h);
                }
                if flat {
                    let s = tab_pos(w, self.id).map(|p| crate::files::flat::banner(&w.tab[p])).unwrap_or_default();
                    fm_status(w, &s, false);
                }
            } else if let Some(folder) = crate::files::wndproc::Folder::copy(pidlfolder) {
                // The window state is in use further up the stack: the message comes when it is free again.
                let _ = crate::files::wndproc::FOLDERS.post(h, crate::files::state::MSG_NAV_COMPLETE, self.id as usize, folder);
            }
        }
        Ok(())
    }

    fn OnNavigationFailed(&self, _pidlfolder: *const ITEMIDLIST) -> windows::core::Result<()> {
        let h = HWND(self.hwnd as *mut c_void);
        if let Some(rc) = fm_win_rc(h) {
            if let Ok(mut guard) = rc.try_borrow_mut() {
                fm_tab_navigation_failed(&mut guard, self.id);
            } else {
                let _ = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(h),
                        crate::files::state::MSG_NAV_FAILED,
                        windows::Win32::Foundation::WPARAM(self.id as usize),
                        windows::Win32::Foundation::LPARAM(0),
                    )
                };
            }
        }
        Ok(())
    }
}

// ---- tab  ----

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
    crate::files::extras::panes_attach(&eb);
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
        crate::files::ctxmenu::attach(&sv, dst_hwnd);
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
        crate::files::extras::panes_detach(&eb);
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

/// FmBrowse: point the tab at a PIDL (BrowseToIDList). False when the tab has no eb yet or Windows refuses.
pub(crate) fn fm_browse(t: &mut FmTab, pidl: *const ITEMIDLIST) -> bool {
    t.hist_pending = false;
    let Some(eb) = t.eb.clone() else {
        return false;
    };
    // The name filter belongs to the folder being left.
    crate::files::view::filter::clear_silent(t);
    unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE).is_ok() }
}

/// Called from OnNavigationComplete (or deferred MSG_NAV_COMPLETE): sync the tab's PIDL, history, title, and selected item.
/// Select the item to reveal. Kept until it is really selected (`fm_refresh_selection` tries again).
pub(crate) fn select_pending(t: &mut FmTab) {
    if let Some(sv) = fm_current_view(t) {
        let flags = (SVSI_SELECT.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0) as u32;
        // SAFETY: pending is a child PIDL owned by the tab.
        let _ = unsafe { sv.SelectItem(t.pending, flags) };
    }
}

/// Runs with every selection check: finish or repeat a pending selection.
pub(crate) fn retry_pending(t: &mut FmTab, selected: i32) {
    if t.pending.is_null() || t.hist_pending {
        return;
    }
    if selected > 0 || t.pending_try == 0 {
        free_pidl(t.pending);
        t.pending = null_mut();
        return;
    }
    t.pending_try -= 1;
    select_pending(t);
}

pub(crate) fn fm_tab_navigated(w: &mut FmWin, id: i32, pidl: *const ITEMIDLIST) {
    let Some(pos) = tab_pos(w, id) else {
        return;
    };
    let active = w.tabs.active == pos as i32;
    let copy = unsafe { ILClone(pidl) };
    let mut w_himl: isize = 0;
    {
        let t = &mut w.tab[pos];
        free_pidl(t.cur);
        t.cur = copy;
        t.searching = false;
        if t.hist_pending {
            t.hist_pending = false;
        } else {
            fm_hist_record(t, pidl);
        }
        // Tab title: the folder display name (SIGDN_NORMALDISPLAY).
        t.title = [0u16; 128];
        if let Ok(name) = unsafe { SHGetNameFromIDList(pidl, SIGDN_NORMALDISPLAY) } {
            let mut b = unsafe { pwstr_vec(name.0) };
            b.push(0);
            copy_wide(&mut t.title, &b);
            unsafe { CoTaskMemFree(Some(name.0 as *const c_void)) };
        }
        // Small tab and breadcrumb icon: system image list index (the image list belongs to the system).
        let mut sfi: SHFILEINFOW = unsafe { zeroed() }; // SAFETY: a plain C struct; zero is valid.
        let flags = SHGFI_FLAGS(SHGFI_PIDL.0 | SHGFI_SYSICONINDEX.0 | SHGFI_SMALLICON.0);
        let himl = unsafe {
            SHGetFileInfoW(
                PCWSTR(pidl as *const u16),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if himl != 0 {
            t.icon = sfi.iIcon;
            w_himl = himl as isize;
        }
        // Item selected after going up to the parent (/select,).
        if !t.pending.is_null() {
            t.pending_try = 14;
            select_pending(t);
        }
    }
    if w_himl != 0 {
        w.himl = w_himl;
    }
    // This folder's initial state (after the saved state is applied): saved on leaving only if it changed.
    // The sort order is no longer forced per tab (fm_apply_sort): each folder uses its own order.
    {
        let t = &mut w.tab[pos];
        t.vs_init = fm_current_view(t).and_then(|sv| crate::files::view::memory::capture(&sv)).unwrap_or_default();
        t.fill_w = -1;
        t.fill_extra = 0;
    }
    if active {
        crate::files::view::memory::fill_soon(w.h);
        fm_refresh_chrome(w);
        if let Some(th) = crate::files::extras::term_held_hwnd(w.h) {
            unsafe {
                if windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() != th {
                    let _ = SetFocus(Some(th));
                }
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(th),
                    crate::files::term::WM_TERM_REFOCUS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    } else {
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
    }
}

/// Called from OnNavigationFailed: restore the history index if a history navigation failed, then report in the status bar.
pub(crate) fn fm_tab_navigation_failed(w: &mut FmWin, id: i32) {
    let Some(pos) = tab_pos(w, id) else {
        return;
    };
    let active = w.tabs.active == pos as i32;
    {
        let t = &mut w.tab[pos];
        if t.hist_pending {
            t.hist_pending = false;
            t.hist.cur = t.hist_from;
        }
        free_pidl(t.pending);
        t.pending = null_mut();
        // Or the next ordinary folder would be taken for a result list.
        t.filter.flat_pending.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    if active {
        fm_status(w, "Windows can't access that location", true);
    }
}

/// Normalize Smart Address Bar shortcuts (`~`, `file:///...`, relative paths, Recycle Bin aliases) (`71-9`).
pub fn resolve_smart_address(raw: &str, current_dir: &str) -> String {
    let t = raw.trim().trim_matches('"');
    if t.is_empty() {
        return String::new();
    }
    let low = t.to_ascii_lowercase();
    if matches!(low.as_str(), "recycle bin" | "tempat sampah" | "trash") {
        return "shell:::{645FF040-5081-101B-9F08-00AA002F954E}".to_string();
    }
    if t == "~" || t.starts_with("~/") || t.starts_with("~\\") {
        let rest = t[1..].trim_start_matches(['/', '\\']).replace('/', "\\");
        return if rest.is_empty() {
            "%USERPROFILE%".to_string()
        } else {
            format!(r"%USERPROFILE%\{rest}")
        };
    }
    if let Some(uri_rest) = low.strip_prefix("file:///").map(|_| &t[8..]) {
        let decoded = percent_decode_utf8(uri_rest).replace('/', "\\");
        return decoded;
    }
    let absolute = t.contains(':')
        || t.starts_with('\\')
        || t.starts_with('/')
        || t.starts_with('%')
        || low.starts_with("shell:");
    if !absolute && !current_dir.is_empty() {
        let joined = std::path::Path::new(current_dir).join(t);
        if joined.exists() {
            return joined.to_string_lossy().into_owned();
        }
    }
    t.to_string()
}

fn percent_decode_utf8(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(byte) = hex {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// FmNavigateTo: translate the address text into a PIDL, then open it in the active tab.
/// `select` = select the last item after going up to the parent (/select,).
pub(crate) fn fm_navigate_to(w: &mut FmWin, text: &str, select: bool) -> bool {
    crate::files::search_view::close(w);
    if let Some(tag) = text.trim().strip_prefix(crate::files::tags::TAG_URI_PREFIX) {
        // A tag opens as a virtual folder of shortcuts (Tags › <tag>); an empty tag opens the Tags root.
        let tag = tag.trim().trim_end_matches('/');
        let dir = if tag.is_empty() {
            Some(crate::files::tags::materialize_root())
        } else {
            crate::files::tags::materialize_tag(tag)
        };
        return match dir {
            Some(d) => fm_navigate_to(w, &d.to_string_lossy(), false),
            None => {
                fm_status(w, "Could not open the tag", true);
                false
            }
        };
    }
    let cur = crate::files::win::cur_path(w);
    let smart = resolve_smart_address(text, &cur);
    let text = if smart.is_empty() { text } else { smart.as_str() };
    let mut norm = [0u16; FM_SEARCH_PATH];
    let _ = w12_fm_normalize_address(Some(text), &mut norm);
    // %VARIABLES% are replaced before SHParseDisplayName.
    // An empty result (failure) makes the parse below fail, same as C.
    let mut expanded = [0u16; FM_SEARCH_PATH];
    let _ = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(
            crate::wide::pcw(&norm),
            Some(&mut expanded[..]),
        )
    };
    let shown = String::from_utf16_lossy(&norm[..wlen(&norm)]);
    let mut pidl: *mut ITEMIDLIST = null_mut();
    let parsed = unsafe {
        windows::Win32::UI::Shell::SHParseDisplayName(
            crate::wide::pcw(&expanded),
            None::<&IBindCtx>,
            &mut pidl,
            0,
            None,
        )
        .is_ok()
    };
    if !parsed || pidl.is_null() {
        fm_status(w, &format!("Windows can't find '{}'", shown), true);
        return false;
    }
    // A file (not a folder, not a browsable archive) typed in the address bar opens with its app, like Explorer.
    if !select && fm_open_if_file(w, pidl) {
        free_pidl(pidl);
        fm_status(w, "", false);
        fm_refresh_chrome(w);
        return true;
    }
    if let Some(t) = fm_active(w) {
        free_pidl(t.pending);
        t.pending = null_mut();
    }
    let ok = if select {
        // /select,: open the parent, then select the last item after navigation completes.
        let parent = unsafe { ILClone(pidl) };
        let _ = unsafe { ILRemoveLastID(Some(parent)) };
        let child = unsafe { ILClone(ILFindLastID(pidl)) };
        let res = match fm_active(w) {
            Some(t) => {
                t.pending = child;
                fm_browse(t, parent)
            }
            None => {
                free_pidl(child);
                false
            }
        };
        free_pidl(parent);
        res
    } else {
        match fm_active(w) {
            Some(t) => fm_browse(t, pidl),
            None => false,
        }
    };
    free_pidl(pidl);
    if !ok {
        if let Some(t) = fm_active(w) {
            free_pidl(t.pending);
            t.pending = null_mut();
        }
        fm_status(w, "Windows can't access that location", true);
        return false;
    }
    fm_status(w, "", false);
    true
}

/// Open `pidl` with its default app when it is a file rather than a folder. Returns false for folders
/// (including .zip, which Explorer browses) so the caller navigates instead.
fn fm_open_if_file(w: &mut FmWin, pidl: *const ITEMIDLIST) -> bool {
    use windows::Win32::System::SystemServices::SFGAO_FOLDER;
    use windows::Win32::UI::Shell::{SHCreateItemFromIDList, SIGDN_FILESYSPATH};
    // SAFETY: pidl is a valid absolute pidl from SHParseDisplayName, alive for the call.
    let Ok(item) = (unsafe { SHCreateItemFromIDList::<windows::Win32::UI::Shell::IShellItem>(pidl) }) else {
        return false;
    };
    let attrs = unsafe { item.GetAttributes(SFGAO_FOLDER) }.unwrap_or_default();
    if attrs.0 & SFGAO_FOLDER.0 != 0 {
        return false;
    }
    let Ok(p) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else { return false };
    let path = String::from_utf16_lossy(unsafe { p.as_wide() });
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    let fp = std::path::PathBuf::from(&path);
    if !fp.is_file() {
        return false;
    }
    crate::files::openwith::activate_file(w.h, &fp) || crate::files::app::fm_address_run(w, &format!("\"{path}\""))
}

/// Like the Explorer address bar: text that is not a location runs as a command (e.g. `cmd`, `alacritty`,
/// `notepad a.txt`) with the active folder as the working directory. Windows finds the name via PATH and App Paths.
pub(crate) fn fm_address_run(w: &mut FmWin, text: &str) -> bool {
    use windows::Win32::UI::Shell::{
        SHGetPathFromIDListW, ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let (file, params) = if let Some(rest) = t.strip_prefix('"') {
        match rest.find('"') {
            Some(i) => (rest[..i].to_string(), rest[i + 1..].trim().to_string()),
            None => (rest.to_string(), String::new()),
        }
    } else {
        match t.find(char::is_whitespace) {
            Some(i) => (t[..i].to_string(), t[i..].trim().to_string()),
            None => (t.to_string(), String::new()),
        }
    };
    if crate::apps::open_builtin(&file, (!params.is_empty()).then_some(params.as_str())) {
        fm_status(w, "", false);
        fm_refresh_chrome(w);
        return true;
    }
    // Working directory: the active folder when it is a file system folder (not This PC, Home, etc.).
    let mut dir = [0u16; 260];
    let has_dir = match fm_active(w) {
        Some(tab) if !tab.cur.is_null() => unsafe { SHGetPathFromIDListW(tab.cur, &mut dir) }.as_bool(),
        _ => false,
    };
    let file_w = crate::wide::to_wide_z(&file);
    let params_w = crate::wide::to_wide_z(&params);
    let mut sei: SHELLEXECUTEINFOW = unsafe { zeroed() }; // SAFETY: a plain C struct; zero is valid.
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
    sei.hwnd = w.h;
    sei.lpFile = crate::wide::pcw(&file_w);
    if !params.is_empty() {
        sei.lpParameters = crate::wide::pcw(&params_w);
    }
    if has_dir {
        sei.lpDirectory = PCWSTR(dir.as_ptr());
    }
    sei.nShow = SW_SHOWNORMAL.0;
    let ok = unsafe { ShellExecuteExW(&mut sei) }.is_ok();
    if ok {
        fm_status(w, "", false);
        // Reset the address to the active folder (the command text is discarded, like Explorer).
        fm_refresh_chrome(w);
    } else {
        fm_status(w, &format!("Windows can't find '{}'", t), true);
    }
    ok
}

/// FmNavigate: open address text without selecting an item.
pub(crate) fn fm_navigate(w: &mut FmWin, text: &str) -> bool {
    fm_navigate_to(w, text, false)
}
