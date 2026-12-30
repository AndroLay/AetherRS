//! What the Windows list says back: a folder is about to open, is open, or could not be opened.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{
    FOLDERSETTINGS, FVM_DETAILS, IExplorerBrowserEvents, IExplorerBrowserEvents_Impl, ILClone, IShellView, SHFILEINFOW,
    SHGetFileInfoW, SHGetNameFromIDList, SHGFI_FLAGS, SHGFI_PIDL, SHGFI_SMALLICON, SHGFI_SYSICONINDEX,
    SIGDN_NORMALDISPLAY, SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_SELECT, SVUIA_ACTIVATE_FOCUS, SVUIA_ACTIVATE_NOFOCUS,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
use windows::core::{Interface, PCWSTR, Ref};

use crate::files::nav::browse::fm_hist_record;
use crate::files::nav::refresh::fm_refresh_chrome;
use crate::files::state::{FmTab, FmWin};
use crate::files::win::{copy_wide, fm_current_view, fm_status, fm_win_rc, fm_with_win, free_pidl, pwstr_vec, tab_pos};

/// Event receiver for one tab. Stores the HWND as isize and the tab id (not a pointer to FmWin).
#[windows::core::implement(IExplorerBrowserEvents)]
pub(crate) struct FmEvents {
    pub(crate) hwnd: isize,
    pub(crate) id: i32,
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
                        // Flat view (search/flat.rs): the search folder picks Content mode when left automatic.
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
            crate::files::asks::view_ready(sv, h);
            let is_active_tab = fm_with_win(h, |w| {
                tab_pos(w, self.id).is_some_and(|pos| pos as i32 == w.tabs.active)
            })
            .unwrap_or(true);
            if !is_active_tab {
                let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_NOFOCUS.0 as u32) };
            } else if let Some(th) = crate::files::term_focus::term_wants_focus(h) {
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
                let flat = tab_pos(w, self.id).is_some_and(|pos| crate::files::search::flat::on_navigated(&w.tab[pos]));
                fm_tab_navigated(w, self.id, pidlfolder);
                if let Some(sv) = tab_pos(w, self.id).and_then(|pos| fm_current_view(&w.tab[pos])) {
                    crate::files::asks::view_ready(&sv, h);
                }
                if flat {
                    let s = tab_pos(w, self.id).map(|p| crate::files::search::flat::banner(&w.tab[p])).unwrap_or_default();
                    fm_status(w, &s, false);
                }
            } else if let Some(folder) = crate::files::nav::events::Folder::copy(pidlfolder) {
                // The window state is in use further up the stack: the message comes when it is free again.
                let _ = FOLDERS.post(h, crate::files::state::MSG_NAV_COMPLETE, self.id as usize, folder);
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
        if let Some(th) = crate::files::term_focus::term_held_hwnd(w.h) {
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

/// The folder a navigation ended in. It is freed with this value.
pub(crate) struct Folder(pub(crate) isize);

impl Folder {
    /// A copy of `pidl`; None when it could not be copied.
    pub fn copy(pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> Option<Folder> {
        if pidl.is_null() {
            return None;
        }
        // SAFETY: the caller hands over a valid item list; the copy belongs to this value.
        let p = unsafe { windows::Win32::UI::Shell::ILClone(pidl) };
        (!p.is_null()).then_some(Folder(p as isize))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        free_pidl(self.0 as *mut _);
    }
}

/// Finished navigations on their way to the frame window (`MSG_NAV_COMPLETE`).
pub(crate) static FOLDERS: aether_core::sync::Mailbox<Folder> = aether_core::sync::Mailbox::new();
