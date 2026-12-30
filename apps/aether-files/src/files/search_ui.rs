//! Search in the open folder and everything below it (Enter in the search box).
//!
//! Results are a Windows search folder with a query condition: Windows walks the files itself
//! (with its index where there is one), results arrive while it works, and the list keeps its menus, columns,
//! sorting and preview. The query is Windows' own search syntax, so `kind:picture`, `size:>10MB`, `date:today`
//! and `content:word` work too; the magnifier menu writes the common ones. For `content:` our own reader
//! (content.rs) adds the file types Windows cannot look into.
//! (Until 2026-12-22 results came from our own index through IExplorerBrowser::FillFromObject, which fails here.)

use aether_core::few::SortFew;
use windows::core::{w, HSTRING, PCWSTR};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IEnumUnknown, CLSCTX_ALL};
use windows::Win32::System::Search::Common::{COP_EQUAL, CT_AND_CONDITION, CT_OR_CONDITION};
use windows::Win32::System::Search::{
    CONDITION_CREATION_DEFAULT, ConditionFactory, ICondition, IConditionFactory2,
    IQueryParser, IQueryParserManager, IQuerySolution, QueryParserManager, SQRO_DONT_SPLIT_WORDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ISearchFolderItemFactory, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    SearchFolderItemFactory,
};
use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;

use crate::files::app::fm_focus_view;
use crate::files::win::{fm_active, fm_status};
use crate::files::flat;
use crate::files::popup::{show_animated_menu, FmMenuItem};
use crate::files::state::{FmWin, MSG_SEARCH_DONE};
use crate::wide::from_wide;

fn set_text(h: HWND, s: &str) {
    let w = HSTRING::from(s);
    // SAFETY: w is NUL-terminated and lives for the call.
    let _ = unsafe { SetWindowTextW(h, PCWSTR(w.as_ptr())) };
}

/// Windows search syntax to a condition. None when the text means nothing to it.
fn condition(text: &str) -> Option<ICondition> {
    // SAFETY: COM is initialized on this thread; every object is reference counted.
    unsafe {
        let m: IQueryParserManager = CoCreateInstance(&QueryParserManager, None, CLSCTX_ALL).ok()?;
        // Keywords are always the English ones the menu writes, whatever language Windows uses.
        const ENGLISH: u16 = 0x0409;
        let p: IQueryParser = m.CreateLoadedParser(w!("SystemIndex"), ENGLISH).ok()?;
        // No natural-language guessing; unfinished words match ("arch" finds "architecture").
        m.InitializeOptions(false, true, &p).ok()?;
        let s: IQuerySolution = p.Parse(&HSTRING::from(text), None::<&IEnumUnknown>).ok()?;
        let mut c = None;
        s.GetQuery(Some(&mut c), None).ok()?;
        let c = c?;
        // Turns "today" and the like into real dates.
        let now = GetLocalTime();
        Some(s.Resolve(&c, SQRO_DONT_SPLIT_WORDS, Some(&now)).unwrap_or(c))
    }
}

/// `text`, or one of the files our own reader found that also passes the other filters in `text`.
fn condition_with(text: &str, paths: &[String]) -> Option<ICondition> {
    let whole = condition(text)?;
    if paths.is_empty() {
        return Some(whole);
    }
    let rest = crate::files::content::split_query(text).map(|q| q.1).unwrap_or_default();
    // SAFETY: COM is initialized on this thread; every object is reference counted.
    unsafe {
        let f: IConditionFactory2 = CoCreateInstance(&ConditionFactory, None, CLSCTX_ALL).ok()?;
        let any = |list: &[Option<ICondition>]| f.CreateCompoundFromArray::<ICondition>(CT_OR_CONDITION, list, CONDITION_CREATION_DEFAULT).ok();
        let leaves: Vec<Option<ICondition>> = paths
            .iter()
            .filter_map(|p| {
                // Not PKEY_ItemPathDisplay: that one shows folders under the names Explorer gives them.
                let key = &windows::Win32::Storage::EnhancedStorage::PKEY_ParsingPath;
                f.CreateStringLeaf::<_, _, ICondition>(key, COP_EQUAL, &HSTRING::from(p.as_str()), PCWSTR::null(), CONDITION_CREATION_DEFAULT).ok()
            })
            .map(Some)
            .collect();
        let mut ours = any(&leaves)?;
        if !rest.is_empty() {
            ours = f.CreateCompoundFromArray(CT_AND_CONDITION, &[Some(ours), Some(condition(&rest)?)], CONDITION_CREATION_DEFAULT).ok()?;
        }
        any(&[Some(whole), Some(ours)])
    }
}

/// A search folder over `root`. Free the PIDL with CoTaskMemFree.
fn results_folder(text: &str, root: &str, paths: &[String]) -> Option<*mut ITEMIDLIST> {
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

/// Whether to route the query through AetherRS's instant USN-refreshed `pcindex` search view
/// (orders of magnitude faster than Windows Search crawls on This PC, drive roots, tags, and
/// advanced filter queries).
fn wants_fast_search(root: &str, text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    if root.starts_with("::")
        || root.starts_with("shell:")
        || root.len() <= 3
        || low.contains("scope:pc")
        || low.contains("tag:")
        || low.contains("hidden:")
        || low.contains("created:")
        || low.contains("kind:archive")
        || low.contains("kind:code")
    {
        return true;
    }
    false
}

/// Search from the open folder. Searching again from a result list starts in the same folder.
pub fn fm_search_start(w: &mut FmWin, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let root = flat::origin(w).unwrap_or_else(|| "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".to_string());
    stop_reading();
    if wants_fast_search(&root, text) {
        let scope_pc = root.starts_with("::")
            || root.starts_with("shell:")
            || text.to_ascii_lowercase().contains("scope:pc");
        crate::files::search_view::start(w, &root, text, scope_pc);
        return;
    }
    crate::files::search_view::close(w);
    if let Some((needle, _)) = crate::files::content::split_query(text) {
        if std::path::Path::new(&root).is_dir() && read_files(w.h, text, &root, needle) {
            fm_status(w, "Looking inside the files\u{2026} Esc to stop", false);
            return;
        }
    }
    show_results(w, text, &root, &[]);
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
fn read_files(h: HWND, text: &str, root: &str, needle: String) -> bool {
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

fn show_results(w: &mut FmWin, text: &str, root: &str, paths: &[String]) {
    let Some(pidl) = results_folder(text, root, paths) else {
        fm_status(w, "This search is not valid. Check the filters in the search box", true);
        return;
    };
    if !flat::go(w, pidl, root, text) {
        fm_status(w, "The search could not be started", true);
    }
    // SAFETY: the browser copied the PIDL.
    unsafe { CoTaskMemFree(Some(pidl as *const _)) };
}

/// Esc: empty the box and go back from the results to the folder.
pub fn fm_search_cancel(w: &mut FmWin) {
    if stop_reading() {
        fm_status(w, "", false);
    }
    if !w.search.0.is_null() {
        set_text(w.search, "");
    }
    let closed_fast = crate::files::search_view::close(w);
    if !closed_fast && !flat::leave(w) {
        fm_status(w, "", false);
    }
    if let Some(t) = fm_active(w) {
        fm_focus_view(t);
    }
}

/// Search box hint, "Search <folder>".
pub fn fm_update_cue(w: &mut FmWin) {
    if w.search.0.is_null() {
        return;
    }
    let cue = match fm_active(w) {
        // In a result list the box searches the original folder again.
        Some(t) if t.filter.flat.load(std::sync::atomic::Ordering::Relaxed) => {
            let root = t.filter.root.lock().map(|s| s.clone()).unwrap_or_default();
            let name = std::path::Path::new(&root).file_name().map(|s| s.to_string_lossy().into_owned());
            format!("Search {}", name.unwrap_or(root))
        }
        Some(t) if t.title[0] != 0 => {
            let n = t.title.iter().position(|&c| c == 0).unwrap_or(t.title.len());
            format!("Search {}", from_wide(&t.title[..n]))
        }
        _ => "Search".to_string(),
    };
    crate::files::wndproc::set_hint(w.search, &cue);
}

/// (menu id, icon, label, search filter). A filter replaces an earlier one with the same keyword.
const FILTERS: &[(usize, &str, &str, &str)] = &[
    (1, "\u{EB9F}", "Pictures", "kind:picture"),
    (2, "\u{E714}", "Videos", "kind:video"),
    (3, "\u{E8D6}", "Music", "kind:music"),
    (4, "\u{E8A5}", "Documents", "kind:document"),
    (5, "\u{E8B7}", "Folders", "kind:folder"),
    (6, "\u{F012}", "Archives", "kind:archive"),
    (7, "\u{E943}", "Code", "kind:code"),
    (11, "\u{E787}", "Today", "date:today"),
    (12, "", "This week", "date:this week"),
    (13, "", "This month", "date:this month"),
    (14, "", "This year", "date:this year"),
    (20, "\u{E9A6}", "Over 1 MB", "size:>1MB"),
    (21, "", "Over 10 MB", "size:>10MB"),
    (22, "", "Over 100 MB", "size:>100MB"),
    (23, "", "Over 1 GB", "size:>1GB"),
    (29, "\u{E7F4}", "Search This PC", "scope:pc"),
    (30, "\u{ED1A}", "Hidden files only", "hidden:only"),
];
const ID_CONTENT: usize = 31;
const ID_CLEAR: usize = 32;
const ID_FAST_WINDOW: usize = 33;
const ID_TAG_BASE: usize = 100;

/// Split search text into the words typed and the filters the menu knows.
fn split_filters(text: &str) -> (String, Vec<&'static str>) {
    let mut rest = format!(" {} ", text.trim());
    let mut on = Vec::new();
    // Longest first, so "size:>100MB" is not read as "size:>10MB" plus leftovers.
    let mut all: Vec<&'static str> = FILTERS.iter().map(|f| f.3).collect();
    all.sort_few_by_key(|f| std::cmp::Reverse(f.len()));
    for f in all {
        let pat = format!(" {f} ");
        if let Some(i) = rest.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
            rest.replace_range(i..i + pat.len(), " ");
            on.push(f);
        }
    }
    (rest.trim().to_string(), on)
}

/// Search text after choosing `pick` in the menu: choosing the active filter again removes it.
pub fn toggle_filter(text: &str, pick: &str) -> String {
    let (words, on) = split_filters(text);
    let kind = pick.split(':').next().unwrap_or("");
    let mut out: Vec<String> = Vec::new();
    if !words.is_empty() {
        out.push(words);
    }
    out.extend(on.iter().filter(|f| !f.starts_with(&format!("{kind}:"))).map(|f| f.to_string()));
    if !on.contains(&pick) {
        out.push(pick.to_string());
    }
    out.join(" ")
}

/// Magnifier menu: filter by scope, type, date, size, tags, or look inside files.
pub(crate) fn filter_menu(w: &mut FmWin, r: RECT) {
    let text = crate::files::win::fm_window_text(w.search);
    let (words, on) = split_filters(&text);
    let in_files = words.to_ascii_lowercase().starts_with("content:");
    let tags = crate::files::tags::list_tags();
    let mut items = Vec::new();
    items.push(FmMenuItem::header("Scope"));
    items.push(FmMenuItem::action(29, "\u{E7F4}", "Search This PC", "", on.contains(&"scope:pc"), true));
    items.push(FmMenuItem::action(ID_FAST_WINDOW, "\u{E721}", "Open Fast Search window", "", false, true));
    for (head, range) in [("Type", 1..=7), ("Date modified", 11..=14), ("Size", 20..=23)] {
        items.push(FmMenuItem::header(head));
        for &(id, glyph, label, f) in FILTERS.iter().filter(|x| range.contains(&x.0)) {
            items.push(FmMenuItem::action(id, glyph, label, "", on.contains(&f), true));
        }
    }
    if !tags.is_empty() {
        items.push(FmMenuItem::header("Tags"));
        let low = text.to_ascii_lowercase();
        for (i, t) in tags.iter().take(8).enumerate() {
            let tok = format!("tag:{}", t.name.to_ascii_lowercase());
            items.push(FmMenuItem::action(ID_TAG_BASE + i, "\u{E8EC}", &t.name, "", low.contains(&tok), true));
        }
    }
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(30, "\u{ED1A}", "Hidden files only", "", on.contains(&"hidden:only"), true));
    items.push(FmMenuItem::action(ID_CONTENT, "\u{E8E4}", "Search inside files", "", in_files, !words.is_empty()));
    items.push(FmMenuItem::action(ID_CLEAR, "\u{E711}", "Clear search", "Esc", false, !text.is_empty()));
    let (mut a, mut b) = (POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom });
    // SAFETY: w.h is our window.
    unsafe {
        let _ = ClientToScreen(w.h, &mut a);
        let _ = ClientToScreen(w.h, &mut b);
    }
    let anchor = RECT { left: a.x, top: a.y, right: b.x, bottom: b.y };
    let Some(id) = show_animated_menu(w.h, w.dark, w.accent, anchor, items) else { return };
    if id == ID_FAST_WINDOW {
        let exe = aether_core::ini::install_dir().join("aethersearch.exe");
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--pc");
        if !text.trim().is_empty() {
            cmd.arg(format!("--query={}", text.trim()));
        }
        let _ = cmd.spawn();
        return;
    }
    if id >= ID_TAG_BASE && id < ID_TAG_BASE + tags.len() {
        let tag_name = &tags[id - ID_TAG_BASE].name;
        let tok = if tag_name.contains(' ') { format!("tag:\"{tag_name}\"") } else { format!("tag:{tag_name}") };
        let next = toggle_filter(&text, &tok);
        if next.trim().is_empty() {
            return fm_search_cancel(w);
        }
        set_text(w.search, &next);
        fm_search_start(w, &next);
        return;
    }
    let next = match id {
        ID_CLEAR => return fm_search_cancel(w),
        ID_CONTENT if in_files => text.replacen("content:", "", 1).replace('"', ""),
        ID_CONTENT => {
            let mut s = format!("content:\"{}\"", words.replace('"', ""));
            for f in on {
                s.push(' ');
                s.push_str(f);
            }
            s
        }
        _ => match FILTERS.iter().find(|f| f.0 == id) {
            Some(f) => toggle_filter(&text, f.3),
            None => return,
        },
    };
    if next.trim().is_empty() {
        return fm_search_cancel(w);
    }
    set_text(w.search, &next);
    fm_search_start(w, &next);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, SHCreateItemFromIDList, SIGDN_FILESYSPATH};

    fn names(root: &std::path::Path, text: &str) -> Vec<String> {
        // SAFETY: test-only COM use on this thread; names and the PIDL are freed.
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let pidl = {
                let own = crate::files::content::split_query(text)
                    .map(|q| crate::files::content::find(root, &q.0, &AtomicBool::new(false)).paths)
                    .unwrap_or_default();
                results_folder(text, &root.to_string_lossy(), &own)
            }.expect("valid search");
            let it: IShellItem = SHCreateItemFromIDList(pidl).unwrap();
            CoTaskMemFree(Some(pidl as *const _));
            let e: IEnumShellItems = it.BindToHandler(None, &BHID_EnumItems).unwrap();
            let mut out = Vec::new();
            loop {
                let (mut a, mut got) = ([None], 0);
                if e.Next(&mut a, Some(&mut got)).is_err() || got == 0 {
                    break;
                }
                let n = a[0].as_ref().unwrap().GetDisplayName(SIGDN_FILESYSPATH).unwrap();
                let p = std::path::PathBuf::from(n.to_string().unwrap());
                CoTaskMemFree(Some(n.0 as *const _));
                out.push(p.file_name().unwrap().to_string_lossy().into_owned());
            }
            out.sort();
            out
        }
    }

    #[test]
    fn finds_names_types_and_text_in_subfolders() {
        let d = std::env::temp_dir().join(format!("aether-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub").join("deep")).unwrap();
        std::fs::write(d.join("report final.txt"), "plain text").unwrap();
        std::fs::write(d.join("sub").join("Report draft.txt"), "the word zebra is here").unwrap();
        std::fs::write(d.join("sub").join("deep").join("photo.png"), vec![0u8; 2 << 20]).unwrap();
        assert_eq!(names(&d, "report"), ["Report draft.txt", "report final.txt"]);
        assert_eq!(names(&d, "repo"), ["Report draft.txt", "report final.txt"]);
        assert_eq!(names(&d, "*.png"), ["photo.png"]);
        assert_eq!(names(&d, "kind:picture"), ["photo.png"]);
        assert_eq!(names(&d, "kind:folder"), ["deep", "sub"]);
        assert_eq!(names(&d, "size:>1MB"), ["photo.png"]);
        assert_eq!(names(&d, "report date:today").len(), 2);
        assert_eq!(names(&d, "content:\"zebra\""), ["Report draft.txt"]);
        assert!(names(&d, "nosuchname").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The folder may be named in the short form (`RUNNER~1`), or show another name than it has on disk.
    #[test]
    fn found_by_real_path_whatever_the_folder_shows() {
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let d = std::env::temp_dir().join(format!("aether long folder name {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let sub = d.join("RealName");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("desktop.ini"), "[.ShellClassInfo]\r\nLocalizedResourceName=Shown Name\r\n").unwrap();
        for (p, a) in [(sub.join("desktop.ini"), "+h"), (sub.clone(), "+r")] {
            assert!(std::process::Command::new("attrib").arg(a).arg(p).status().unwrap().success());
        }
        std::fs::write(sub.join("b.md"), "a zebra").unwrap();
        std::fs::write(d.join("c.rs"), "a zebra").unwrap();
        let sorted = |root: &std::path::Path| {
            let mut n = names(root, "content:zebra");
            n.sort();
            n
        };
        assert_eq!(sorted(&d), ["b.md", "c.rs"]);
        let long = HSTRING::from(d.as_os_str());
        let mut b = [0u16; 512];
        // SAFETY: both buffers live for the call.
        let n = unsafe { GetShortPathNameW(&long, Some(&mut b)) } as usize;
        let short = String::from_utf16_lossy(&b[..n]);
        // Drives can have short names switched off; then this is the long name again.
        assert_eq!(sorted(std::path::Path::new(&short)), ["b.md", "c.rs"], "{short}");
        let _ = std::process::Command::new("attrib").arg("-r").arg(&sub).status();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Types without a Windows reader are found too, and the other filters still apply.
    #[test]
    fn words_inside_code_and_office_files() {
        let d = std::env::temp_dir().join(format!("aether-content-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("deep")).unwrap();
        for n in ["a.txt", "b.md", "c.rs", "d.json", "deep/e.log"] {
            std::fs::write(d.join(n), "first line\nthe Zebra crossing\n").unwrap();
        }
        std::fs::write(d.join("other.md"), "nothing here").unwrap();
        // A Word file whose text is split over two runs, stored without compression.
        let xml = b"<w:p><w:r><w:t>the ze</w:t></w:r><w:r><w:t>bra crossing</w:t></w:r></w:p>";
        let (name, n) = (b"word/document.xml", xml.len() as u32);
        let mut z = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        z.extend([n.to_le_bytes(), n.to_le_bytes()].concat());
        z.extend([name.len() as u8, 0, 0, 0]);
        z.extend(name);
        z.extend(xml);
        let dir_at = z.len() as u32;
        z.extend(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
        z.extend([n.to_le_bytes(), n.to_le_bytes()].concat());
        z.extend([name.len() as u8, 0]);
        z.extend([0u8; 12]);
        z.extend([0u8; 4]);
        z.extend(name);
        let dir_len = z.len() as u32 - dir_at;
        z.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        z.extend([dir_len.to_le_bytes(), dir_at.to_le_bytes()].concat());
        z.extend([0, 0]);
        std::fs::write(d.join("deep/f.docx"), z).unwrap();
        let mut all = names(&d, "content:\"zebra crossing\"");
        all.sort();
        assert_eq!(all, ["a.txt", "b.md", "c.rs", "d.json", "e.log", "f.docx"]);
        assert_eq!(names(&d, "content:\"zebra crossing\" ext:.md"), ["b.md"]);
        assert!(names(&d, "content:\"no such words\"").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
