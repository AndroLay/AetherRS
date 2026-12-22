//! Dolphin-style filter bar (2026-11-26): typing in the search box filters the active folder immediately
//! (no index, no folder change). Enter still runs a deep search (search_ui.rs).
//!
//! How it works: the filter is set via IFolderFilterSite::SetFilter and then
//! the view is re-enumerated; IFolderFilter::ShouldShow filters each item. No file dialog mode and
//! the folder is not reloaded. IFolderFilterSite comes from ExplorerBrowser (its IShellView does not support this QI).
//! (ICommDlgBrowser::IncludeObject was tried first on 2026-11-26: requested by DefView
//! but never called by the Windows 11 ItemsView.)

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use windows::core::{implement, Error, Interface, Ref, Result};
use windows::Win32::Foundation::{HWND, S_FALSE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    IFolderFilter, IFolderFilterSite, IFolderFilter_Impl, IShellFolder, StrRetToStrW, SBSP_ABSOLUTE,
    SHGDNF, SHGDN_FORPARSING, SHGDN_INFOLDER,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::{FmTab, FmWin};

/// Per-tab site state shared with the ExplorerBrowser site object: the filter text and
/// "hide the navigation tree" (second pane of the split view, split.rs).
pub struct SiteState {
    text: Mutex<String>,
    pub no_nav: AtomicBool,
    /// The tab is showing the flat view (flat.rs) / navigation to it is in progress.
    pub flat: AtomicBool,
    pub flat_pending: AtomicBool,
    /// Folder the results came from, and the search text (empty for the flat view).
    pub root: Mutex<String>,
    pub query: Mutex<String>,
    /// View state kept when the same folder is reloaded (reload).
    keep: Mutex<Option<String>>,
}

pub type FilterText = Arc<SiteState>;

pub(crate) const FM_TIMER_FILTER: usize = 0xF17;

pub(crate) fn new_text() -> FilterText {
    Arc::new(SiteState { text: Mutex::new(String::new()), no_nav: AtomicBool::new(false),
        flat: AtomicBool::new(false),
        flat_pending: AtomicBool::new(false),
        root: Mutex::new(String::new()),
        query: Mutex::new(String::new()),
        keep: Mutex::new(None),
    })
}

fn get(f: &FilterText) -> String {
    f.text.lock().map(|s| s.clone()).unwrap_or_default()
}

fn set(f: &FilterText, v: &str) {
    if let Ok(mut s) = f.text.lock() {
        *s = v.to_string();
    }
}

#[implement(IFolderFilter)]
struct FmFilter {
    text: FilterText,
}

impl IFolderFilter_Impl for FmFilter_Impl {
    fn ShouldShow(&self, psf: Ref<'_, IShellFolder>, _folder: *const ITEMIDLIST, item: *const ITEMIDLIST) -> Result<()> {
        let pat = get(&self.text).trim().to_lowercase();
        let Some(sf) = psf.as_ref() else { return Ok(()) };
        if pat.is_empty() || item.is_null() {
            return Ok(());
        }
        let names = item_names(sf, item);
        if names.is_empty() || names.iter().any(|n| matches(&pat, &n.to_lowercase())) {
            Ok(())
        } else {
            Err(Error::from_hresult(S_FALSE))
        }
    }

    fn GetEnumFlags(&self, _: Ref<'_, IShellFolder>, _: *const ITEMIDLIST, _: *mut HWND, _: *mut u32) -> Result<()> {
        // The view's default enumeration flags (follow the hidden files setting).
        Ok(())
    }
}

/// Display name and file name (with extension) of child item `pidl`.
fn item_names(sf: &IShellFolder, pidl: *const ITEMIDLIST) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: sf lives during the call; STRRET is converted then freed by StrRetToStrW/CoTaskMemFree.
    unsafe {
        for flags in [SHGDN_INFOLDER, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0)] {
            let mut sr = STRRET::default();
            if sf.GetDisplayNameOf(pidl, flags, &mut sr).is_ok() {
                let mut p = windows::core::PWSTR::null();
                if StrRetToStrW(&mut sr, Some(pidl), &mut p).is_ok() && !p.is_null() {
                    let s = String::from_utf16_lossy(p.as_wide());
                    CoTaskMemFree(Some(p.0 as *const _));
                    if !s.is_empty() && !s.starts_with("::") {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

/// Match a pattern (lowercase): without `*`/`?` = contains; with wildcards = full glob, like Dolphin.
pub(crate) fn matches(pat: &str, name: &str) -> bool {
    if !pat.contains(['*', '?']) {
        return name.contains(pat);
    }
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Reload the tab's folder without adding history (the new view asks for the pane state again).
pub(crate) fn reload(t: &mut FmTab) {
    // View mode, icon size, and sort order stay the same after the reload.
    let state = fm_current_view(t).and_then(|sv| crate::files::viewstate::capture(&sv));
    if let Ok(mut k) = t.filter.keep.lock() {
        *k = state;
    }
    if let (Some(eb), false) = (t.eb.clone(), t.cur.is_null()) {
        t.hist_from = t.hist.cur;
        t.hist_pending = true;
        // SAFETY: cur is the tab's absolute PIDL.
        if unsafe { eb.BrowseToIDList(t.cur, SBSP_ABSOLUTE) }.is_err() {
            t.hist_pending = false;
        }
    }
}

/// View state handed over by `reload` (one-shot, read by OnNavigationPending).
pub(crate) fn take_keep(f: &FilterText) -> Option<String> {
    f.keep.lock().ok().and_then(|mut k| k.take())
}

/// Search box EN_CHANGE: delay briefly so it does not reload on every keystroke.
pub(crate) fn on_edit_change(h: HWND) {
    // SAFETY: timer owned by the frame window.
    unsafe {
        let _ = SetTimer(Some(h), FM_TIMER_FILTER, 160, None);
    }
}

/// Filter timer: apply the search box text to the active tab.
pub(crate) fn on_timer(w: &mut FmWin) {
    // SAFETY: timer owned by the frame window.
    unsafe {
        let _ = KillTimer(Some(w.h), FM_TIMER_FILTER);
    }
    let text = crate::files::frame::fm_window_text(w.search).trim().to_string();
    apply(w, &text);
}

/// Apply `text` as the active tab's filter.
pub(crate) fn apply(w: &mut FmWin, text: &str) {
    let Some(t) = fm_active(w) else { return };
    use std::sync::atomic::Ordering::Relaxed;
    if t.filter.flat.load(Relaxed) || t.filter.flat_pending.load(Relaxed) {
        return; // deep search results are not filtered again
    }
    // "kind:picture" and the like are for the real search; as a name filter they would hide every file.
    let text = if text.contains(':') { "" } else { text };
    let old = get(&t.filter);
    if old == text {
        return;
    }
    set(&t.filter, text);
    install(t);
    let msg = if text.is_empty() { String::new() } else { format!("Filter: \"{text}\" · Enter = search subfolders · Esc = clear") };
    fm_status(w, &msg, false);
}

/// Set/remove the filter on the tab's ExplorerBrowser (IFolderFilterSite), then re-enumerate the active view.
fn install(t: &FmTab) {
    let Some(eb) = t.eb.as_ref() else { return };
    // SAFETY: ExplorerBrowser owned by the tab; the filter object is held by the browser until replaced/removed.
    unsafe {
        if let Ok(site) = eb.cast::<IFolderFilterSite>() {
            if get(&t.filter).is_empty() {
                let _ = site.SetFilter(None::<&windows::core::IUnknown>);
            } else {
                let f: IFolderFilter = FmFilter { text: t.filter.clone() }.into();
                let _ = site.SetFilter(&f);
            }
        }
        if let Some(sv) = fm_current_view(t) {
            let _ = sv.Refresh();
        }
    }
}

/// Clear the filter without reloading (used before navigation/searches that create a new view anyway).
pub(crate) fn clear_silent(t: &FmTab) {
    set(&t.filter, "");
}

pub(crate) fn active(t: &FmTab) -> bool {
    !get(&t.filter).is_empty()
}

