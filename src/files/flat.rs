//! Flat view (2026-11-26), the replacement for Dolphin's "expandable tree view": every item in the active folder and
//! all of its subfolders in one list, with a Folder column (Ctrl+Shift+F; Esc or Back = the original folder).
//!
//! A collapsible tree inside the list is not supported by the built-in Windows item view (IExplorerBrowser).
//! Uses a Windows search folder (ISearchFolderItemFactory) scoped to the active folder with no condition:
//! Windows enumerates the contents incrementally (index when available, otherwise a direct crawl), so there is no
//! item limit and the context menu/preview/columns stay built-in. (IExplorerBrowser::FillFromObject was tried
//! first on 2026-11-26 and always returned E_FAIL on this host.)

use std::sync::atomic::Ordering;

use windows::core::HSTRING;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    ISearchFolderItemFactory, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    SearchFolderItemFactory, SBSP_ABSOLUTE,
};

use crate::files::app::{fm_active, fm_status};
use crate::files::state::{FmTab, FmWin};

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: local property name.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

/// Columns of a result list: the folder matters as much as the name.
pub(crate) fn columns() -> Vec<PROPERTYKEY> {
    ["System.ItemNameDisplay", "System.ItemFolderPathDisplay", "System.DateModified", "System.Size"]
        .iter()
        .filter_map(|n| key(n))
        .collect()
}

/// Folder the results belong to: the open folder, or the one a flat view or search started from.
pub(crate) fn origin(w: &mut FmWin) -> Option<String> {
    let from = fm_active(w).and_then(|t| {
        let on = t.filter.flat.load(Ordering::Relaxed);
        on.then(|| t.filter.root.lock().map(|s| s.clone()).unwrap_or_default())
    });
    from.filter(|s| !s.is_empty()).or_else(|| crate::files::bar::fm_tab_path(w, w.tabs.active))
}

/// Show the result folder `pidl` in the active tab. `query` is empty for the flat view.
pub(crate) fn go(w: &mut FmWin, pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST, root: &str, query: &str) -> bool {
    // A second search replaces the first one's results, so one Esc still returns to the folder.
    let again = fm_active(w).is_some_and(|t| t.filter.flat.load(Ordering::Relaxed));
    // The instant filter may still be waiting for the text just typed; it must not hide the results.
    // SAFETY: timer owned by the frame window.
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(w.h), crate::files::filter::FM_TIMER_FILTER)
    };
    let Some(t) = fm_active(w) else { return false };
    let Some(eb) = t.eb.clone() else { return false };
    crate::files::filter::clear_silent(t);
    for (slot, v) in [(&t.filter.root, root), (&t.filter.query, query)] {
        if let Ok(mut s) = slot.lock() {
            *s = v.to_string();
        }
    }
    t.filter.flat_pending.store(true, Ordering::Relaxed);
    if again {
        t.hist_from = t.hist.cur;
        t.hist_pending = true;
    }
    // SAFETY: absolute PIDL that lives for the call.
    let ok = unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE) }.is_ok();
    if !ok {
        t.filter.flat_pending.store(false, Ordering::Relaxed);
        t.hist_pending = false;
    }
    ok
}

/// Status bar text for a flat view or search.
pub(crate) fn banner(t: &FmTab) -> String {
    let q = t.filter.query.lock().map(|s| s.clone()).unwrap_or_default();
    if q.is_empty() {
        return "Flat view: everything in the folder and its subfolders · Esc to go back".into();
    }
    let root = t.filter.root.lock().map(|s| s.clone()).unwrap_or_default();
    let name = std::path::Path::new(&root).file_name().map(|s| s.to_string_lossy().into_owned());
    match name.filter(|_| !root.starts_with("::")) {
        Some(n) => format!("Results for \"{q}\" in {n} and its subfolders · Esc to go back"),
        None => format!("Results for \"{q}\" · Esc to go back"),
    }
}

/// Ctrl+Shift+F.
pub(crate) fn start(w: &mut FmWin) {
    let Some(dir) = origin(w).filter(|p| p.len() >= 2 && (p.as_bytes()[1] == b':' || p.starts_with("\\\\")))
    else {
        fm_status(w, "Flat view only works for folders on disk", true);
        return;
    };
    let name = std::path::Path::new(&dir).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(dir.clone());
    // SAFETY: COM STA on the UI thread; the PIDL from GetIDList is freed after navigation starts.
    let pidl = unsafe {
        (|| -> windows::core::Result<*mut windows::Win32::UI::Shell::Common::ITEMIDLIST> {
            let f: ISearchFolderItemFactory = CoCreateInstance(&SearchFolderItemFactory, None, CLSCTX_ALL)?;
            f.SetDisplayName(&HSTRING::from(format!("Everything in {name}")))?;
            let root: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir.as_str()), None)?;
            let scope: IShellItemArray = SHCreateShellItemArrayFromShellItem(&root)?;
            f.SetScope(&scope)?;
            let _ = f.SetVisibleColumns(&columns());
            f.GetIDList()
        })()
    };
    let pidl = match pidl {
        Ok(p) if !p.is_null() => p,
        _ => {
            fm_status(w, "Could not create the flat view", true);
            return;
        }
    };
    if !go(w, pidl, &dir, "") {
        fm_status(w, "Could not open the flat view", true);
    }
    // SAFETY: BrowseToIDList copies the PIDL.
    unsafe { CoTaskMemFree(Some(pidl as *const _)) };
}

/// OnNavigationComplete: mark whether the tab is in flat view (or no longer).
pub(crate) fn on_navigated(t: &FmTab) -> bool {
    let on = t.filter.flat_pending.swap(false, Ordering::Relaxed);
    t.filter.flat.store(on, Ordering::Relaxed);
    on
}

/// Esc: leave flat view (go back in history). `false` = the tab is not in flat view.
pub(crate) fn leave(w: &mut FmWin) -> bool {
    let on = fm_active(w).is_some_and(|t| t.filter.flat.load(Ordering::Relaxed));
    if on {
        crate::files::bar::fm_hist_go(w, -1);
        fm_status(w, "", false);
    }
    on
}
