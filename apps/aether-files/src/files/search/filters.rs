//! The menu beside the search box: kind, date, size, and tags. They are words in the box, so they can be typed too.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use aether_core::few::SortFew;
use crate::files::popup::{FmMenuItem, show_animated_menu};
use crate::files::search::start::{fm_search_cancel, fm_search_start, set_text};
use crate::files::state::FmWin;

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
