//! Source: `w12fm_search.inc` 1-191 (used by `aetherfiles.cpp`).
//! Deviations: the `n` field is dropped (count = `pidl.len()`); PIDLs are freed via `free_result`, not Drop; InitializeCriticalSection is replaced by `FX_CS` (static Mutex).
//! Lintas-file: `files::app` (fm_active, fm_pos, fm_status, fm_focus_view), `files::model` (w12_fx_*), `fm_logic::w12_fm_under_folder`.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH, WPARAM};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{CreateThread, THREAD_CREATION_FLAGS};
use windows::Win32::UI::Controls::EM_SETCUEBANNER;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    SHCreateShellItemArrayFromIDLists, SHGetPathFromIDListW, SHParseDisplayName, EBF_NONE,
    SBSP_ABSOLUTE,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, SetWindowTextW};

use crate::files::app::{fm_active, fm_focus_view, fm_pos, fm_status};
use crate::files::model::{w12_fx_close, w12_fx_open, w12_fx_path, w12_fx_search};
use crate::files::state::{
    FmSearchJob, FmSearchResult, FmWin, FM_SEARCH_MAX, FM_SEARCH_PATH, FM_SEARCH_QUERY,
    FM_SEARCH_SCAN, FX_CS, FX_OPEN, FX_PATH, FX_VIEW, MSG_SEARCH_DONE, PCIDLIST_ABSOLUTE,
};
use crate::fm_logic::w12_fm_under_folder;
use crate::search::{w12_search_make_query, W12SearchHit, W12SearchQuery};
use crate::wide::{from_wide, pcw, to_wide, to_wide_z};

/// Cut at the first NUL (C string behavior).
fn until_nul(s: &[u16]) -> &[u16] {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    &s[..end]
}

/// UTF-16 units of `s` up to the first NUL, limited to `max` units (same as lstrcpynW).
fn clip_utf16(s: &str, max: usize) -> Vec<u16> {
    s.encode_utf16().take_while(|&c| c != 0).take(max).collect()
}

/// FmSearchInit: index path = %LOCALAPPDATA%\AetherRSShell\files.idx. If the variable is missing
/// or too long, the path stays empty and the index is never opened.
pub fn fm_search_init() {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let local: Vec<u16> = local.encode_wide().collect();
    if local.is_empty() || local.len() >= MAX_PATH as usize - 32 {
        return;
    }
    let mut path = local;
    path.extend(to_wide("\\AetherRSShell\\files.idx"));
    let mut arr = [0u16; MAX_PATH as usize];
    let n = path.len().min(arr.len() - 1);
    arr[..n].copy_from_slice(&path[..n]);
    *FX_PATH.borrow_mut() = arr;
}

/// FmSearchShutdown: close the index if it is open.
pub fn fm_search_shutdown() {
    let _guard = FX_CS.lock().unwrap_or_else(|e| e.into_inner());
    if FX_OPEN.get() {
        w12_fx_close(&mut FX_VIEW.borrow_mut());
        FX_OPEN.set(false);
    }
}

/// FmNowFt: the current time in FILETIME units (100 ns since 1601).
fn fm_now_ft() -> u64 {
    // SAFETY: GetSystemTimeAsFileTime has no preconditions; the value is only read.
    let ft = unsafe { GetSystemTimeAsFileTime() };
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

/// FmSearchFreeResult: free every PIDL. The `Vec` container is freed by the caller (Box::from_raw).
fn free_result(res: &FmSearchResult) {
    for &pidl in &res.pidl {
        // SAFETY: each PIDL was created by SHParseDisplayName (CoTaskMemAlloc) and is freed only once here.
        unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
    }
}

/// Set a window's text (SetWindowTextW). Failure is ignored, same as C.
fn set_text(h: HWND, s: &str) {
    let wide = to_wide_z(s);
    // SAFETY: wide is NUL-terminated and lives for the call.
    let _ = unsafe { SetWindowTextW(h, pcw(&wide)) };
}

/// SHParseDisplayName for one path. Returns a PIDL (CoTaskMemAlloc) or None.
fn parse_display_name(path: &str) -> Option<PCIDLIST_ABSOLUTE> {
    let wide = to_wide_z(path);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: wide is NUL-terminated and lives for the call; pidl is written by the function.
    let res = unsafe { SHParseDisplayName(pcw(&wide), None::<&IBindCtx>, &mut pidl, 0, None) };
    if res.is_ok() && !pidl.is_null() {
        Some(pidl as PCIDLIST_ABSOLUTE)
    } else {
        None
    }
}

/// FmSearchCollect: collect result PIDLs from the index for a query and folder. Called under FX_CS.
/// Empty folder = no filter (matches `W12FmUnderFolder`).
fn fm_search_collect(query: &[u16], folder: &[u16]) -> Vec<PCIDLIST_ABSOLUTE> {
    let mut out: Vec<PCIDLIST_ABSOLUTE> = Vec::new();
    let text = from_wide(until_nul(query));
    let mut sq = W12SearchQuery::default();
    w12_search_make_query(&text, &mut sq);
    if sq.length <= 0 {
        return out;
    }
    let folder_text = from_wide(until_nul(folder));
    let view = FX_VIEW.borrow();
    let mut hits = vec![W12SearchHit::default(); FM_SEARCH_SCAN];
    let n = w12_fx_search(&view, &sq, fm_now_ft(), &mut hits);
    if n <= 0 {
        return out;
    }
    let mut path = [0u16; FM_SEARCH_PATH];
    for hit in hits.iter().take(n as usize) {
        if out.len() >= FM_SEARCH_MAX {
            break;
        }
        let units = w12_fx_path(&view, hit.reference as u32, &mut path);
        if units <= 0 {
            continue;
        }
        let units = (units as usize).min(path.len());
        let full = from_wide(until_nul(&path[..units]));
        if !w12_fm_under_folder(&full, Some(folder_text.as_str())) {
            continue;
        }
        if let Some(pidl) = parse_display_name(&full) {
            out.push(pidl);
        }
    }
    out
}

/// FmSearchThread: search worker on a separate thread. Opens the index if not open yet,
/// collects PIDLs, then sends the results to the window via MSG_SEARCH_DONE.
/// `param` is the `Box<FmSearchJob>` from `fm_search_start`; this thread owns it.
unsafe extern "system" fn fm_search_thread(param: *mut c_void) -> u32 {
    if param.is_null() {
        return 0;
    }
    // SAFETY: param was made by Box::into_raw in fm_search_start and is used only by this thread.
    let job: Box<FmSearchJob> = unsafe { Box::from_raw(param as *mut FmSearchJob) };
    // SAFETY: CoInitializeEx is called once per thread; hr decides CoUninitialize at the end.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut res = FmSearchResult {
        gen: job.gen,
        tab_id: job.tab_id,
        indexed: false,
        pidl: Vec::new(),
    };
    {
        let _guard = FX_CS.lock().unwrap_or_else(|e| e.into_inner());
        if !FX_OPEN.get() {
            let path = from_wide(until_nul(&FX_PATH.borrow()[..]));
            let ok = w12_fx_open(&path, &mut FX_VIEW.borrow_mut());
            FX_OPEN.set(ok);
        }
        res.indexed = FX_OPEN.get();
        if res.indexed {
            res.pidl = fm_search_collect(&job.query, &job.folder);
        }
    }
    let raw = Box::into_raw(Box::new(res));
    // SAFETY: job.hwnd is the file window; if sending fails, ownership returns to this thread.
    let posted = unsafe {
        PostMessageW(Some(job.hwnd), MSG_SEARCH_DONE, WPARAM(0), LPARAM(raw as isize))
    };
    if posted.is_err() {
        // SAFETY: raw comes from Box::into_raw above and has not been handed to the window.
        let res = unsafe { Box::from_raw(raw) };
        free_result(&res);
    }
    drop(job);
    if hr.is_ok() {
        // SAFETY: pairs with the successful CoInitializeEx (S_OK or S_FALSE).
        unsafe { CoUninitialize() };
    }
    0
}

/// FmSearchStart: run an index search for the active tab on a separate thread. Results arrive via MSG_SEARCH_DONE.
pub fn fm_search_start(w: &mut FmWin, text: &str) {
    let (has_eb, cur) = match fm_active(w) {
        Some(t) => (t.eb.is_some(), t.cur),
        None => return,
    };
    if !has_eb {
        return;
    }
    // A deep search replaces the instant filter (the result view is created anew).
    if let Some(t) = fm_active(w) {
        crate::files::filter::clear_silent(t);
    }
    let mut job = Box::new(FmSearchJob {
        hwnd: w.h,
        gen: 0,
        tab_id: 0,
        query: [0; FM_SEARCH_QUERY],
        folder: [0; MAX_PATH as usize],
    });
    let query = clip_utf16(text, FM_SEARCH_QUERY - 1);
    job.query[..query.len()].copy_from_slice(&query);
    if !cur.is_null() {
        let mut p = [0u16; MAX_PATH as usize];
        // SAFETY: cur is the active tab's live folder PIDL; p is MAX_PATH long.
        if unsafe { SHGetPathFromIDListW(cur, &mut p) }.as_bool() {
            let n = until_nul(&p).len().min(job.folder.len() - 1);
            job.folder[..n].copy_from_slice(&p[..n]);
        }
    }
    job.tab_id = w.tabs.id[w.tabs.active as usize];
    w.search_gen = w.search_gen.wrapping_add(1);
    job.gen = w.search_gen;
    let raw = Box::into_raw(job);
    // SAFETY: raw is owned by the new thread if CreateThread succeeds; on failure it is freed below.
    let created = unsafe {
        CreateThread(
            None,
            0,
            Some(fm_search_thread),
            Some(raw as *const c_void),
            THREAD_CREATION_FLAGS(0),
            None,
        )
    };
    match created {
        Ok(th) => {
            // SAFETY: th is the newly created thread handle and is not used again.
            let _ = unsafe { CloseHandle(th) };
            fm_status(w, "Mencari...", false);
        }
        Err(_) => {
            // SAFETY: the thread was not created, so raw still belongs to the UI thread.
            drop(unsafe { Box::from_raw(raw) });
            fm_status(w, "The search could not be started.", true);
        }
    }
}

/// FmSearchCancel (Esc): discard the running search, clear the box, then return to the active tab's folder.
pub fn fm_search_cancel(w: &mut FmWin) {
    w.search_gen = w.search_gen.wrapping_add(1);
    if !w.search.0.is_null() {
        set_text(w.search, "");
    }
    // Copy eb (AddRef) and cur, then release the borrow before calling COM.
    let target = match fm_active(w) {
        Some(t) if t.searching => match &t.eb {
            Some(eb) if !t.cur.is_null() => Some((eb.clone(), t.cur)),
            _ => None,
        },
        _ => None,
    };
    if let Some((eb, cur)) = target {
        if let Some(t) = fm_active(w) {
            t.searching = false;
            // This folder is already in the history: this back navigation does not record it again.
            t.hist_pending = true;
        }
        // SAFETY: cur is the tab's folder PIDL still held by the tab.
        let ok = unsafe { eb.BrowseToIDList(cur, SBSP_ABSOLUTE) }.is_ok();
        if !ok {
            if let Some(t) = fm_active(w) {
                t.hist_pending = false;
            }
        }
    }
    fm_status(w, "", false);
    if let Some(t) = fm_active(w) {
        fm_focus_view(t);
    }
}

/// FmSearchDone: search results arrived on the UI thread. Installed as the tab contents if its generation is still the latest.
/// # Safety
/// `lparam` must hold the `Box<FmSearchResult>` pointer sent by `fm_search_thread` via MSG_SEARCH_DONE.
pub unsafe fn fm_search_done(w: &mut FmWin, lparam: LPARAM) {
    if lparam.0 == 0 {
        return;
    }
    // SAFETY: pointer from Box::into_raw in fm_search_thread; ownership moves here.
    let res: Box<FmSearchResult> = unsafe { Box::from_raw(lparam.0 as *mut FmSearchResult) };
    let pos = fm_pos(w, res.tab_id);
    let usable = pos >= 0
        && res.gen == w.search_gen
        && w.tab.get(pos as usize).is_some_and(|t| t.eb.is_some());
    if !usable {
        free_result(&res);
        return;
    }
    let idx = pos as usize;
    if !res.indexed {
        fm_status(w, "The search index is not available yet.", true);
        free_result(&res);
        return;
    }
    let eb = w.tab[idx].eb.clone();
    let mut ok = false;
    if let Some(eb) = eb {
        // SAFETY: res.pidl holds live PIDLs from SHParseDisplayName, still held by `res`.
        if let Ok(psia) = unsafe { SHCreateShellItemArrayFromIDLists(&res.pidl) } {
            // SAFETY: eb and psia are live COM objects on the UI thread.
            ok = unsafe { eb.FillFromObject(&psia, EBF_NONE) }.is_ok();
            // psia is released before the PIDLs are freed, same as Release in C.
            drop(psia);
        }
    }
    if ok {
        w.tab[idx].searching = true;
    }
    let n = res.pidl.len();
    let text = if n == 0 {
        "No results in this folder.".to_string()
    } else {
        format!("{n} search result(s).")
    };
    fm_status(w, &text, false);
    free_result(&res);
}

/// FmSearchDone without a window (C: `FmSearchDone(nullptr, res)` -> FmSearchFreeResult, w12fm_search.inc:156-160).
/// The Box ownership is taken and freed here so results do not leak when the window is gone.
/// # Safety
/// Same as `fm_search_done`: `lparam` must hold the `Box<FmSearchResult>` pointer from MSG_SEARCH_DONE.
pub unsafe fn fm_search_discard(lparam: LPARAM) {
    if lparam.0 == 0 {
        return;
    }
    // SAFETY: pointer from Box::into_raw in fm_search_thread; ownership moves here.
    let res: Box<FmSearchResult> = unsafe { Box::from_raw(lparam.0 as *mut FmSearchResult) };
    free_result(&res);
}

/// FmUpdateCue: search box hint text, "Search <tab title>" following the active tab.
pub fn fm_update_cue(w: &mut FmWin) {
    if w.search.0.is_null() {
        return;
    }
    let cue = match fm_active(w) {
        Some(t) if t.title[0] != 0 => format!("Search {}", from_wide(until_nul(&t.title[..]))),
        _ => "Search".to_string(),
    };
    let wide = to_wide_z(&cue);
    // SAFETY: wide is NUL-terminated and lives for SendMessageW (synchronous call).
    unsafe {
        SendMessageW(
            w.search,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        )
    };
}
