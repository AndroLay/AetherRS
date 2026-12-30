//! Watch each window's active folder and update the view when its contents change.
//!
//! In shell mode without explorer.exe, DefView receives no change notifications (SHChangeNotify), so deleted/new
//! files only appeared after F5. Each window holds one FindFirstChangeNotificationW handle
//! (not ReadDirectoryChangesW, see the IRP leak of 2026-11-13) for the active tab's folder; the message loop waits on it
//! together with messages. Signal -> debounce timer -> folder contents compared with the last snapshot (name + size) ->
//! only changed items are inserted/removed via IShellFolderView::AddObject/RemoveObject.
//! No full reload: finished thumbnails, scroll position, and selection stay; memory holds only the name snapshot.
//!
//! The first version used IShellView::Refresh and also watched attributes; OneDrive keeps changing file attributes
//! so the view reloaded repeatedly and thumbnails never finished.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    IFolderView, IShellFolder, IShellFolderView, SHGetPathFromIDListW, StrRetToStrW, SHGDNF, SHGDN_FORPARSING,
    SHGDN_INFOLDER, SVGIO_ALLVIEW,
};
use windows::core::Interface;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, IsChild, KillTimer, SetTimer};

use crate::files::state::{FmWin, WINS};
use crate::sync::SyncCell;

/// Window timer: update the view shortly after the last change.
pub(crate) const FM_TIMER_WATCH: usize = 9;
const DEBOUNCE_MS: u32 = 300;
/// Above this, no snapshot is kept (saves memory); changes use a full Refresh.
const MAX_SNAP: usize = 20_000;
/// This many changes at once (bulk copy/delete) are faster with a full Refresh.
const MAX_INCR: usize = 300;

/// Lowercase name -> (original name, size).
type Snap = HashMap<String, (String, u64)>;

struct Watch {
    h: HWND,
    /// Active tab PIDL when the handle was created (cheap marker: changes on every navigation/tab switch).
    pidl: *const ITEMIDLIST,
    ev: HANDLE,
    dir: String,
    snap: Option<Snap>,
}

static WATCHES: SyncCell<RefCell<Vec<Watch>>> = SyncCell::new(RefCell::new(Vec::new()));

fn close(ev: HANDLE) {
    if !ev.is_invalid() && !ev.0.is_null() {
        // SAFETY: handle from FindFirstChangeNotificationW owned by this module.
        let _ = unsafe { FindCloseChangeNotification(ev) };
    }
}

/// Folder contents without hidden/system files (which the built-in view also hides). None when too large.
fn list(dir: &str) -> Option<Snap> {
    const HIDDEN_SYSTEM: u32 = 0x2 | 0x4;
    let mut m = Snap::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.file_attributes() & HIDDEN_SYSTEM != 0 {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        m.insert(name.to_lowercase(), (name, if md.is_dir() { 0 } else { md.len() }));
        if m.len() > MAX_SNAP {
            return None;
        }
    }
    Some(m)
}

fn open(pidl: *const ITEMIDLIST) -> (HANDLE, String) {
    let Some(dir) = crate::files::state::pidl_to_path(pidl) else {
        return (HANDLE::default(), String::new()); // virtual folder (This PC, Home, etc.): leave it to DefView
    };
    let wide = crate::wide::to_wide_z(&dir);
    // Name and size only; attributes deliberately not (OneDrive keeps changing them).
    let filter = FILE_NOTIFY_CHANGE(FILE_NOTIFY_CHANGE_FILE_NAME.0 | FILE_NOTIFY_CHANGE_DIR_NAME.0 | FILE_NOTIFY_CHANGE_SIZE.0);
    // SAFETY: wide is NUL-terminated.
    match unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, filter) } {
        Ok(h) if !h.is_invalid() => (h, dir),
        _ => (HANDLE::default(), String::new()),
    }
}

/// Sync the watch list with each window's active tab folder. Cheap when nothing changed.
/// Returns the handles the message loop must wait on.
pub(crate) fn sync() -> Vec<HANDLE> {
    let mut want: Vec<(HWND, *const ITEMIDLIST)> = Vec::new();
    for (h, rc) in WINS.borrow().iter() {
        if h.0.is_null() {
            continue;
        }
        if let Ok(w) = rc.try_borrow() {
            let a = w.tabs.active;
            if a >= 0 && (a as usize) < w.tab.len() {
                want.push((w.h, w.tab[a as usize].cur as *const ITEMIDLIST));
            }
        }
    }
    let mut ws = WATCHES.borrow_mut();
    ws.retain(|x| {
        let keep = want.iter().any(|(h, p)| *h == x.h && *p == x.pidl);
        if !keep {
            close(x.ev);
        }
        keep
    });
    for (h, p) in want {
        if !ws.iter().any(|x| x.h == h) {
            let (ev, dir) = open(p);
            // Snapshot taken when the folder opens: later changes are compared against it.
            let snap = if ev.0.is_null() { None } else { list(&dir) };
            ws.push(Watch { h, pidl: p, ev, dir, snap });
        }
    }
    ws.iter().filter(|x| !x.ev.0.is_null() && !x.ev.is_invalid()).map(|x| x.ev).collect()
}

/// Handle `ev` fired: re-arm it and schedule an update of its owner window.
pub(crate) fn fired(ev: HANDLE) {
    let ws = WATCHES.borrow();
    if let Some(x) = ws.iter().find(|x| x.ev == ev) {
        // SAFETY: valid handle owned by this module; timer on this thread's frame window.
        unsafe {
            let _ = FindNextChangeNotification(ev);
            let _ = SetTimer(Some(x.h), FM_TIMER_WATCH, DEBOUNCE_MS, None);
        }
    }
}

/// Item parsing name (relative to the folder) in lowercase.
unsafe fn child_name(sf: &IShellFolder, pidl: *const ITEMIDLIST) -> Option<String> {
    let mut sr = STRRET::default();
    sf.GetDisplayNameOf(pidl, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut sr).ok()?;
    let mut p = PWSTR::null();
    StrRetToStrW(&mut sr, Some(pidl), &mut p).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s.map(|s| s.to_lowercase())
}

/// Timer fired: insert/remove changed items, unless the user is renaming.
pub(crate) fn on_timer(w: &mut FmWin) {
    // SAFETY: timer owned by this window.
    let _ = unsafe { KillTimer(Some(w.h), FM_TIMER_WATCH) };
    // With explorer.exe running, DefView already updates itself; do not double up.
    if crate::files::frame::explorer_process_running() {
        return;
    }
    let h = w.h;
    let Some(t) = crate::files::app::fm_active(w) else { return };
    let Some(sv) = crate::files::app::fm_current_view(t) else { return };
    // SAFETY: GetWindow/GetFocus only read window state.
    unsafe {
        if let Ok(hv) = sv.GetWindow() {
            let f = GetFocus();
            if !f.0.is_null() && IsChild(hv, f).as_bool() {
                let mut cls = [0u16; 16];
                let n = GetClassNameW(f, &mut cls) as usize;
                if String::from_utf16_lossy(&cls[..n]).eq_ignore_ascii_case("Edit") {
                    let _ = SetTimer(Some(h), FM_TIMER_WATCH, 1000, None);
                    return;
                }
            }
        }
    }
    let term_had_focus = crate::files::extras::term_has_focus(w);
    let term_h = w.term;
    // The list is taken out while the view changes: Refresh and SetFocus run other handlers of this window.
    let (dir, was) = {
        let mut ws = WATCHES.borrow_mut();
        let Some(x) = ws.iter_mut().find(|x| x.h == h) else { return };
        (x.dir.clone(), x.snap.take())
    };
    let now = list(&dir);
    let keep = |snap| {
        // Another folder may have been opened meanwhile.
        if let Some(x) = WATCHES.borrow_mut().iter_mut().find(|x| x.h == h && x.dir == dir) {
            x.snap = snap;
        }
    };
    let (Some(old), Some(new)) = (was.as_ref(), now.as_ref()) else {
        keep(now);
        if term_had_focus {
            crate::files::extras::term_hold_focus(h, term_h, 600);
        }
        let _ = unsafe { sv.Refresh() };
        if term_had_focus && unsafe { GetFocus() } != term_h {
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(term_h)) };
        }
        return;
    };
    // Size changed = remove then insert again (thumbnail and size are refreshed).
    let removed: Vec<&String> = old
        .iter()
        .filter(|(k, (_, sz))| new.get(*k).is_none_or(|(_, s2)| s2 != sz))
        .map(|(k, _)| k)
        .collect();
    let added: Vec<&String> = new
        .iter()
        .filter(|(k, (_, sz))| old.get(*k).is_none_or(|(_, s0)| s0 != sz))
        .map(|(_, (orig, _))| orig)
        .collect();
    if removed.is_empty() && added.is_empty() {
        return keep(now);
    }
    let ok = removed.len() + added.len() <= MAX_INCR && unsafe { apply_incr(&sv, &removed, &added) };
    if !ok {
        if term_had_focus {
            crate::files::extras::term_hold_focus(h, term_h, 600);
        }
        let _ = unsafe { sv.Refresh() };
        if term_had_focus && unsafe { GetFocus() } != term_h {
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(term_h)) };
        }
    }
    keep(now);
    crate::files::viewstate::fill_soon(h);
}

/// Remove `removed` (lowercase names) and insert `added` (original names) into the view. False when the interface is missing.
/// Deduplicates against items already present in DefView so copy/paste never produces double entries.
unsafe fn apply_incr(sv: &windows::Win32::UI::Shell::IShellView, removed: &[&String], added: &[&String]) -> bool {
    let (Ok(sfv), Ok(fv)) = (sv.cast::<IShellFolderView>(), sv.cast::<IFolderView>()) else { return false };
    let Ok(sf) = fv.GetFolder::<IShellFolder>() else { return false };

    let mut existing = std::collections::HashSet::<String>::new();
    let mut kill: Vec<*mut ITEMIDLIST> = Vec::new();
    let n = fv.ItemCount(SVGIO_ALLVIEW).unwrap_or(0);
    for i in 0..n {
        if let Ok(p) = fv.Item(i) {
            if let Some(low) = child_name(&sf, p) {
                let want_remove = removed.iter().any(|r| **r == low);
                let is_dup = !existing.insert(low.clone());
                if want_remove || is_dup {
                    kill.push(p);
                } else {
                    CoTaskMemFree(Some(p as *const _));
                }
            } else {
                CoTaskMemFree(Some(p as *const _));
            }
        }
    }
    for p in kill {
        let _ = sfv.RemoveObject(Some(p));
        CoTaskMemFree(Some(p as *const _));
    }
    // Names that were explicitly removed are no longer present in the view and may be re-added.
    for r in removed {
        existing.remove(*r);
    }

    for name in added {
        let low = name.to_lowercase();
        if !existing.insert(low) {
            continue; // Already in DefView (e.g. inserted by DefView's own paste/notify); do not double-insert.
        }
        let wn = crate::wide::to_wide_z(name);
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if sf.ParseDisplayName(HWND::default(), None, PCWSTR(wn.as_ptr()), None, &mut pidl, std::ptr::null_mut()).is_ok()
            && !pidl.is_null()
        {
            let _ = sfv.AddObject(pidl);
            // DefView copies the PIDL (ILClone, like ReactOS CDefView); our copy is freed.
            CoTaskMemFree(Some(pidl as *const _));
        }
    }
    true
}
