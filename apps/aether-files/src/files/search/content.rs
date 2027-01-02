//! Reads the files themselves when the search asks for words inside them.

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    ISearchFolderItemFactory, IShellItem, IShellItemArray, SearchFolderItemFactory, SHCreateItemFromParsingName,
    SHCreateShellItemArrayFromShellItem,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::core::HSTRING;

use crate::files::search::flat;
use crate::files::search::start::condition_with;
use crate::files::state::{FmWin, MSG_SEARCH_DONE};
use crate::files::win::fm_status;

/// A search folder over `root`. Free the PIDL with CoTaskMemFree.
pub(crate) fn results_folder(text: &str, root: &str, paths: &[String]) -> Option<*mut ITEMIDLIST> {
    let c = condition_with(text, paths)?;
    // SAFETY: COM as above; GetIDList hands over ownership of the PIDL.
    unsafe {
        let f: ISearchFolderItemFactory = CoCreateInstance(&SearchFolderItemFactory, None, CLSCTX_ALL).ok()?;
        f.SetDisplayName(&HSTRING::from(format!("Results for {text}"))).ok()?;
        let root: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(root), None).ok()?;
        let scope: IShellItemArray = SHCreateShellItemArrayFromShellItem(&root).ok()?;
        f.SetScope(&scope).ok()?;
        f.SetCondition(&c).ok()?;
        let _ = f.SetVisibleColumns(&flat::columns());
        f.GetIDList().ok().filter(|p| !p.is_null())
    }
}

/// Our own reader at work for a `content:` search. Setting its flag ends it without a result.
static READING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
/// Results on their way to the window that asked.
static READS: aether_core::sync::Mailbox<Read> = aether_core::sync::Mailbox::new();

struct Read {
    text: String,
    root: String,
    found: crate::files::content::Found,
    stop: Arc<AtomicBool>,
}

/// True when a reader was still busy.
pub(crate) fn stop_reading() -> bool {
    let old = READING.lock().unwrap_or_else(|e| e.into_inner()).take();
    old.map(|f| f.store(true, Ordering::Relaxed)).is_some()
}

/// Read the files on a worker thread; `MSG_SEARCH_DONE` brings the result. False when it could not start.
pub(crate) fn read_files(h: HWND, text: &str, root: &str, needle: String) -> bool {
    let stop = Arc::new(AtomicBool::new(false));
    *READING.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop.clone());
    let (h, text, root) = (h.0 as isize, text.to_string(), root.to_string());
    let done = move || {
        let found = crate::files::content::find(std::path::Path::new(&root), &needle, &stop);
        let _ = READS.post_raw(h, MSG_SEARCH_DONE, 0, Read { text, root, found, stop });
    };
    let ok = std::thread::Builder::new().name("search-files".into()).spawn(done).is_ok();
    if !ok {
        stop_reading();
    }
    ok
}

/// `MSG_SEARCH_DONE`: show what the reader found together with what Windows finds.
pub(crate) fn on_read(h: HWND, lp: LPARAM) {
    if let Some(r) = READS.take(h, lp) {
        crate::files::win::fm_with_win(h, |w| show_read(w, r));
    }
}

fn show_read(w: &mut FmWin, r: Read) {
    if r.stop.load(Ordering::Relaxed) {
        return;
    }
    stop_reading();
    show_results(w, &r.text, &r.root, &r.found.paths);
    if r.found.more {
        return fm_status(w, "Many files match; not all of them are shown. Add more words to narrow it down", false);
    }
    let cloud = match r.found.cloud {
        0 => None,
        1 => Some("1 file that is only in the cloud was not searched".to_string()),
        n => Some(format!("{n} files that are only in the cloud were not searched")),
    };
    let big = match r.found.big {
        0 => None,
        1 => Some("1 document larger than 32 MB was not searched".to_string()),
        n => Some(format!("{n} documents larger than 32 MB were not searched")),
    };
    let notes: Vec<String> = [cloud, big].into_iter().flatten().map(|n| crate::lang::tr(&n).into_owned()).collect();
    if !notes.is_empty() {
        fm_status(w, &notes.join(" \u{b7} "), false);
    }
}

pub(crate) fn show_results(w: &mut FmWin, text: &str, root: &str, paths: &[String]) {
    let Some(pidl) = results_folder(text, root, paths) else {
        // When Windows Search (WSearch / SystemIndex) is stopped or unavailable,
        // fall back seamlessly to AetherRS's own instant index + live disk walker.
        crate::files::search::results::start(w, root, text, false);
        return;
    };
    if !flat::go(w, pidl, root, text) {
        crate::files::search::results::start(w, root, text, false);
    }
    // SAFETY: the browser copied the PIDL.
    unsafe { CoTaskMemFree(Some(pidl as *const _)) };
}
