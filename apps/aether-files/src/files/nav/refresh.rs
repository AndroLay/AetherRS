//! Everything that has to say the same as the list: title, address, details, places, and the bar at the bottom.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERVIEWMODE, FVM_DETAILS, FVM_ICON, FVM_SMALLICON,
    IFolderView, IFolderView2, SHFILEINFOW, SHGetFileInfoW, SHGetNameFromIDList, SHGFI_FLAGS, SHGFI_ICON, SHGFI_PIDL,
    SHGFI_SMALLICON, SIGDN_DESKTOPABSOLUTEEDITING, SVGIO_ALLVIEW, SVGIO_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, ICON_SMALL, SendMessageW, SetWindowTextW, WM_SETICON};
use windows::core::{Interface, PCWSTR};

use crate::files::panes::{pane_on, pane_store};
use crate::files::search::start::fm_update_cue;
use crate::files::state::FmWin;
use crate::files::view::options::{MAX, MIN, view2};
use crate::files::win::{
    cat_wide, copy_wide, fm_active, fm_current_view, fm_folder_view, fm_status, fm_tab_path, pwstr_vec, wide_z,
};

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
    crate::files::nav::terminal::term_follow(w);
    fm_refresh_selection(w);
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

pub(crate) fn fm_refresh_selection(w: &mut FmWin) {
    // The active tab's view has selected items: IFolderView::ItemCount(SVGIO_SELECTION) > 0.
    let mut has = false;
    let (mut n_sel, mut n_all, mut details, mut vm_val, mut vm_sz) = (0, 0, w.details, w.view_mode, w.view_icon_sz);
    if let Some(t) = fm_active(w) {
        if let Some(fv) = fm_current_view(t).and_then(|sv| sv.cast::<IFolderView>().ok()) {
            if let Ok(n) = unsafe { fv.ItemCount(SVGIO_SELECTION) } {
                has = n > 0;
                n_sel = n;
                crate::files::nav::events::retry_pending(t, n);
            }
            n_all = unsafe { fv.ItemCount(SVGIO_ALLVIEW) }.unwrap_or(0);
            if let Ok(fv2) = fv.cast::<IFolderView2>() {
                let mut vm = FOLDERVIEWMODE(0);
                let mut sz = 0i32;
                if unsafe { fv2.GetViewModeAndIconSize(&mut vm, &mut sz) }.is_ok() {
                    details = vm == FVM_DETAILS;
                    vm_val = vm.0;
                    vm_sz = sz;
                }
            }
        }
    }
    let found = crate::files::asks::found(w.h);
    if let Some(f) = &found {
        has = f.path.is_some();
        (n_sel, n_all) = (i32::from(has), f.total);
    }
    if crate::files::win::is_dialog() {
        let sel = if has { crate::files::win::selected_paths(w) } else { Vec::new() };
        crate::files::picker::selection_changed(&sel);
    }
    if has != w.has_sel || n_sel != w.n_sel || n_all != w.n_items || details != w.details || vm_val != w.view_mode || vm_sz != w.view_icon_sz {
        w.has_sel = has;
        w.n_sel = n_sel;
        w.n_items = n_all;
        w.details = details;
        w.view_mode = vm_val;
        w.view_icon_sz = vm_sz;
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
    }
    crate::files::places::this_pc::sync(w);
    // Sync native Dolphin-style sidebar active path and right-side Details & Live Preview pane.
    let cur_dir = crate::files::win::cur_path(w);
    if !cur_dir.is_empty() {
        crate::files::view::memory::record_recent_location(&cur_dir);
    }
    let side_dir = if !cur_dir.is_empty() {
        cur_dir
    } else {
        fm_tab_path(w, w.tabs.active).unwrap_or_default()
    };
    crate::files::places::sidebar::set_active_path(w.sidebar, &side_dir);
    let sel_path = if let Some(f) = found {
        f.path
    } else if n_sel == 1 {
        fm_active(w)
            .and_then(|t| fm_folder_view(t))
            .and_then(|fv| unsafe { fv.GetSelection(false) }.ok())
            .and_then(|arr| unsafe { arr.GetItemAt(0) }.ok())
            .and_then(|it| unsafe { it.GetDisplayName(windows::Win32::UI::Shell::SIGDN_FILESYSPATH) }.ok())
            .and_then(|p| {
                let s = unsafe { p.to_string() }.ok();
                unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const c_void)) };
                s
            })
    } else {
        None
    };
    let title = fm_active(w).map(|t| crate::wide::from_wide(&t.title)).unwrap_or_default();
    crate::files::details::set_place(w.details_pane, &title, &side_dir);
    let note = if n_sel > 1 { crate::files::status::sel_label(w).unwrap_or_default() } else { String::new() };
    crate::files::details::set_note(w.details_pane, &note);
    // Nothing selected: the pane describes the open folder itself.
    let shown = sel_path.or_else(|| {
        // By shape only: this runs three times a second, and asking a disconnected network drive would freeze
        // the window. The background loader finds out whether the folder is there.
        let b = side_dir.as_bytes();
        let on_disk = (b.len() >= 3 && b[1] == b':') || side_dir.starts_with(r"\\\\");
        (n_sel == 0 && on_disk).then(|| side_dir.clone())
    });
    crate::files::details::update(w.details_pane, shown.as_deref(), n_sel, n_all, false);
    crate::files::status::sel_changed(w);
}

/// Refresh the active folder view (FmCommand REFRESH): clear live thumbs, refresh drives & details, IShellView::Refresh.
pub(crate) fn fm_nav_refresh(w: &mut FmWin) {
    let cur_dir = crate::files::win::cur_path(w);
    if !cur_dir.is_empty() {
        crate::files::view::memory::record_recent_location(&cur_dir);
    }
    if !cur_dir.is_empty() {
    }
    crate::files::places::sidebar::refresh_drives(w.sidebar);
    crate::files::places::this_pc::refresh(w.h);
    let Some(t) = fm_active(w) else {
        return;
    };
    if t.eb.is_none() {
        return;
    }
    if let Some(sv) = fm_current_view(t) {
        let _ = unsafe { sv.Refresh() };
    }
    crate::files::details::update(w.details_pane, None, w.n_sel, w.n_items, true);
    fm_refresh_selection(w);
    fm_status(w, "Refreshed", false);
}

/// Explicitly turn the right-side Details/Icon pane ON or OFF.
pub(crate) fn pane_set(w: &mut FmWin, on: bool) {
    pane_store(on);
    crate::files::layout::fm_layout(w);
    fm_refresh_selection(w);
    let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
}

/// Alt+P / Alt+Shift+P: cleanly toggle the single right-side Details/Icon pane ON or OFF.
pub(crate) fn pane_toggle(w: &mut FmWin, _details: bool) {
    let currently_on = pane_on(true);
    pane_set(w, !currently_on);
}

/// The next larger or smaller of the usual icon sizes, for the arrow keys.
pub(crate) fn zoom_step(w: &mut FmWin, up: bool) {
    const SIZES: [f32; 8] = [MIN, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0, MAX];
    let now = MIN * (MAX / MIN).powf(crate::files::view::options::zoom_pos(w));
    let next = if up { SIZES.iter().find(|&&s| s > now + 1.0) } else { SIZES.iter().rev().find(|&&s| s < now - 1.0) };
    if let Some(s) = next {
        zoom_set(w, (s / MIN).ln() / (MAX / MIN).ln());
    }
}

/// Set the icon size from the slider position (0..1); smoothly covers Small (16 px / FVM_SMALLICON) through Extra large (256 px / FVM_ICON).
pub(crate) fn zoom_set(w: &mut FmWin, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let size = (((MIN * (MAX / MIN).powf(t)) / 4.0).round() as i32 * 4).clamp(16, 256);
    let Some(fv) = view2(w) else { return };
    let (mut vm, mut cur) = (FOLDERVIEWMODE(0), 0i32);
    // SAFETY: active view owned by the UI thread.
    unsafe {
        let _ = fv.GetViewModeAndIconSize(&mut vm, &mut cur);
        if size <= 24 {
            if vm != FVM_SMALLICON {
                crate::files::view::mode::apply_folder_view_mode(&fv, FVM_SMALLICON, 16);
            }
        } else {
            let eff = size.clamp(32, 256);
            if vm != FVM_ICON || cur != eff {
                crate::files::view::mode::apply_folder_view_mode(&fv, FVM_ICON, eff);
            }
        }
        let _ = InvalidateRect(Some(w.h), None, false);
    }
    fm_refresh_selection(w);
    let label = if size <= 24 {
        "Small icons (16 px)".to_string()
    } else {
        format!("Icon size {} px", size.clamp(32, 256))
    };
    fm_status(w, &label, false);
}
