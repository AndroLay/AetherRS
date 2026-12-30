//! Tags of the selected files.

use windows::Win32::Foundation::RECT;

use crate::files::menus::popup::screen_pt;
use crate::files::state::FmWin;
use crate::files::win::selected_paths;

/// Top-toolbar Tags dropdown menu (synced 100% with sidebar Tags and `%LOCALAPPDATA%\AetherRS\file-tags.ini`).
pub(crate) fn tags_menu(w: &mut FmWin, anchor: RECT) {
    use crate::files::menus::popup::{FmMenuItem, show_animated_menu};
    let all_tags = crate::files::tags::list_tags();
    let sel = selected_paths(w);
    let mut items = Vec::new();
    items.push(FmMenuItem::header("Open tagged files"));
    for (i, td) in all_tags.iter().enumerate() {
        items.push(FmMenuItem::tag(100 + i, td.color, &td.name, td.count));
    }
    if !sel.is_empty() && !all_tags.is_empty() {
        items.push(FmMenuItem::sep());
        items.push(FmMenuItem::header("Tag selected"));
        let first_p = std::path::Path::new(&sel[0]);
        for (i, td) in all_tags.iter().enumerate() {
            let on = crate::files::tags::has_tag(&td.name, first_p);
            items.push(FmMenuItem::action(300 + i, "\u{E8EC}", &td.name, "", on, true));
        }
    }
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(201, "\u{E710}", "New custom tag on selected...", "", false, !sel.is_empty()));
    items.push(FmMenuItem::action(203, "\u{E70F}", "Manage tags...", "", false, true));
    items.push(FmMenuItem::action(204, "\u{E790}", "Highlight tagged files", "", crate::files::tags::highlights_enabled(), true));
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(202, "\u{ED1A}", "Hide Tags button", "", false, true));

    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    let Some(id) = show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) else {
        return;
    };
    if id >= 100 && id < 100 + all_tags.len() {
        let tag_url = format!("aether-tag://{}", all_tags[id - 100].name);
        crate::files::nav::browse::fm_navigate_to(w, &tag_url, true);
    } else if id >= 300 && id < 300 + all_tags.len() {
        let tag_name = &all_tags[id - 300].name;
        for p in &sel {
            let _ = crate::files::tags::toggle_tag(tag_name, std::path::Path::new(p));
        }
        crate::files::places::sidebar::refresh_drives(w.sidebar);
        crate::files::nav::refresh::fm_refresh_selection(w);
    } else if id == 201 {
        if let Some(name) = crate::app_frame::prompt_text(w.h, "New Custom Tag", "Enter tag name:", "") {
            let name = name.trim();
            if !name.is_empty() {
                for p in &sel {
                    let _ = crate::files::tags::add_custom_tag(name, std::path::Path::new(p));
                }
                crate::files::places::sidebar::refresh_drives(w.sidebar);
                crate::files::nav::refresh::fm_refresh_selection(w);
            }
        }
    } else if id == 203 {
        crate::files::tag_manager::show_manager(w.h);
    } else if id == 204 {
        let next = !crate::files::tags::highlights_enabled();
        crate::files::tags::set_highlights_enabled(next);
    } else if id == 202 {
        w.tags_bar = false;
        let st = crate::ini::IniStore::new();
        let _ = st.set("files", "tags_bar", "0");
        let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
    }
}
