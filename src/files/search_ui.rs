//! Search in the open folder and everything below it (Enter in the search box).
//!
//! Results are a Windows search folder with a query condition: Windows walks the files itself
//! (with its index where there is one), results arrive while it works, and the list keeps its menus, columns,
//! sorting and preview. The query is Windows' own search syntax, so `kind:picture`, `size:>10MB`, `date:today`
//! and `content:word` work too; the magnifier menu writes the common ones.
//! (Until 2026-12-22 results came from our own index through IExplorerBrowser::FillFromObject, which fails here.)

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IEnumUnknown, CLSCTX_ALL};
use windows::Win32::System::Search::{
    ICondition, IQueryParser, IQueryParserManager, IQuerySolution, QueryParserManager, SQRO_DONT_SPLIT_WORDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ISearchFolderItemFactory, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    SearchFolderItemFactory,
};
use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;

use crate::files::app::{fm_active, fm_focus_view, fm_status};
use crate::files::flat;
use crate::files::popup::{show_animated_menu, FmMenuItem};
use crate::files::state::FmWin;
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

/// A search folder over `root`. Free the PIDL with CoTaskMemFree.
fn results_folder(text: &str, root: &str) -> Option<*mut ITEMIDLIST> {
    let c = condition(text)?;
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

/// Search from the open folder. Searching again from a result list starts in the same folder.
pub fn fm_search_start(w: &mut FmWin, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let Some(root) = flat::origin(w) else {
        fm_status(w, "Open a folder to search in it", true);
        return;
    };
    let Some(pidl) = results_folder(text, &root) else {
        fm_status(w, "This search is not valid. Check the filters in the search box", true);
        return;
    };
    if !flat::go(w, pidl, &root, text) {
        fm_status(w, "The search could not be started", true);
    }
    // SAFETY: the browser copied the PIDL.
    unsafe { CoTaskMemFree(Some(pidl as *const _)) };
}

/// Esc: empty the box and go back from the results to the folder.
pub fn fm_search_cancel(w: &mut FmWin) {
    if !w.search.0.is_null() {
        set_text(w.search, "");
    }
    if !flat::leave(w) {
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
    (11, "\u{E787}", "Today", "date:today"),
    (12, "", "This week", "date:this week"),
    (13, "", "This month", "date:this month"),
    (14, "", "This year", "date:this year"),
    (21, "\u{E9A6}", "Over 10 MB", "size:>10MB"),
    (22, "", "Over 100 MB", "size:>100MB"),
    (23, "", "Over 1 GB", "size:>1GB"),
];
const ID_CONTENT: usize = 31;
const ID_CLEAR: usize = 32;

/// Split search text into the words typed and the filters the menu knows.
fn split_filters(text: &str) -> (String, Vec<&'static str>) {
    let mut rest = format!(" {} ", text.trim());
    let mut on = Vec::new();
    // Longest first, so "size:>100MB" is not read as "size:>10MB" plus leftovers.
    let mut all: Vec<&'static str> = FILTERS.iter().map(|f| f.3).collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.len()));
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

/// Magnifier menu: filter by type, date and size, or look inside files.
pub(crate) fn filter_menu(w: &mut FmWin, r: RECT) {
    let text = crate::files::frame::fm_window_text(w.search);
    let (words, on) = split_filters(&text);
    let in_files = words.to_ascii_lowercase().starts_with("content:");
    let mut items = Vec::new();
    for (head, range) in [("Type", 1..=5), ("Date modified", 11..=14), ("Size", 21..=23)] {
        items.push(FmMenuItem::header(head));
        for &(id, glyph, label, f) in FILTERS.iter().filter(|x| range.contains(&x.0)) {
            items.push(FmMenuItem::action(id, glyph, label, "", on.contains(&f), true));
        }
    }
    items.push(FmMenuItem::sep());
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
            let pidl = results_folder(text, &root.to_string_lossy()).expect("valid search");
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
        std::fs::write(d.join("laporan akhir.txt"), "isi biasa").unwrap();
        std::fs::write(d.join("sub").join("Laporan Awal.txt"), "kata zebra di sini").unwrap();
        std::fs::write(d.join("sub").join("deep").join("photo.png"), vec![0u8; 2 << 20]).unwrap();
        assert_eq!(names(&d, "laporan"), ["Laporan Awal.txt", "laporan akhir.txt"]);
        assert_eq!(names(&d, "lapo"), ["Laporan Awal.txt", "laporan akhir.txt"]);
        assert_eq!(names(&d, "*.png"), ["photo.png"]);
        assert_eq!(names(&d, "kind:picture"), ["photo.png"]);
        assert_eq!(names(&d, "kind:folder"), ["deep", "sub"]);
        assert_eq!(names(&d, "size:>1MB"), ["photo.png"]);
        assert_eq!(names(&d, "laporan date:today").len(), 2);
        assert_eq!(names(&d, "content:\"zebra\""), ["Laporan Awal.txt"]);
        assert!(names(&d, "tidakada").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
