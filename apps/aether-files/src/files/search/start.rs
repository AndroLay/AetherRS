//! What is typed in the search box becomes a search: of names in our index, or of Windows where that knows more.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
use windows::Win32::System::Com::{CoCreateInstance, IEnumUnknown, CLSCTX_ALL};
use windows::Win32::System::Search::Common::{COP_EQUAL, CT_AND_CONDITION, CT_OR_CONDITION};
use windows::Win32::System::Search::{
    CONDITION_CREATION_DEFAULT, ConditionFactory, ICondition, IConditionFactory2,
    IQueryParser, IQueryParserManager, IQuerySolution, QueryParserManager, SQRO_DONT_SPLIT_WORDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::files::search::flat;
use crate::files::state::FmWin;
use crate::files::win::{fm_active, fm_status};
use crate::wide::from_wide;
use crate::files::search::content::{read_files, show_results, stop_reading};
use crate::files::search::words::for_windows;

pub(crate) fn set_text(h: HWND, s: &str) {
    let w = HSTRING::from(s);
    // SAFETY: w is NUL-terminated and lives for the call.
    let _ = unsafe { SetWindowTextW(h, PCWSTR(w.as_ptr())) };
}

/// Windows search syntax to a condition. None when the text means nothing to it.
fn condition(text: &str) -> Option<ICondition> {
    // SAFETY: COM is initialized on this thread; every object is reference counted.
    unsafe {
        let m: IQueryParserManager = CoCreateInstance(&QueryParserManager, None, CLSCTX_ALL).ok()?;
        // Windows in another language still does not know all English keywords; `for_windows` names those.
        const ENGLISH: u16 = 0x0409;
        let p: IQueryParser = m.CreateLoadedParser(w!("SystemIndex"), ENGLISH).ok()?;
        // No natural-language guessing; unfinished words match ("arch" finds "architecture").
        m.InitializeOptions(false, true, &p).ok()?;
        let s: IQuerySolution = p.Parse(&HSTRING::from(for_windows(text)), None::<&IEnumUnknown>).ok()?;
        let mut c = None;
        s.GetQuery(Some(&mut c), None).ok()?;
        let c = c?;
        // Turns "today" and the like into real dates.
        let now = GetLocalTime();
        Some(s.Resolve(&c, SQRO_DONT_SPLIT_WORDS, Some(&now)).unwrap_or(c))
    }
}

/// `text`, or one of the files our own reader found that also passes the other filters in `text`.
pub(crate) fn condition_with(text: &str, paths: &[String]) -> Option<ICondition> {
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
        crate::files::search::results::start(w, &root, text, scope_pc);
        return;
    }
    crate::files::search::results::close(w);
    if let Some((needle, _)) = crate::files::content::split_query(text) {
        if std::path::Path::new(&root).is_dir() && read_files(w.h, text, &root, needle) {
            fm_status(w, "Looking inside the files\u{2026} Esc to stop", false);
            return;
        }
    }
    show_results(w, text, &root, &[]);
}

/// Esc: empty the box and go back from the results to the folder.
pub fn fm_search_cancel(w: &mut FmWin) {
    if stop_reading() {
        fm_status(w, "", false);
    }
    if !w.search.0.is_null() {
        set_text(w.search, "");
    }
    let closed_fast = crate::files::search::results::close(w);
    if !closed_fast && !flat::leave(w) {
        fm_status(w, "", false);
    }
    if let Some(t) = fm_active(w) {
        crate::files::asks::focus_view(t);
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
    crate::files::edits::set_hint(w.search, &cue);
}

#[cfg(test)]
mod tests {
    use crate::files::search::content::results_folder;
    use std::sync::atomic::AtomicBool;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::IShellItem;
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
        for when in ["today", "this week", "this month", "this year"] {
            assert_eq!(names(&d, &format!("report date:{when}")).len(), 2, "{when}");
        }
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
            assert!(aether_core::start::Command::new("attrib").arg(a).arg(p).status().unwrap().success());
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
        let _ = aether_core::start::Command::new("attrib").arg("-r").arg(&sub).status();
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
