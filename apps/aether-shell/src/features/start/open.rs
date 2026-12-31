//! A click or Enter: opens what is there.

use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Shutdown::LockWorkStation;
use aether_shell_rt::bar::{MAXAPPS, PAN};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prefs::ini_string;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::win::{MSG, sf};
use crate::features::panel_area::ids::{
    PAN_ID_START_ALL_APP, PAN_ID_START_ALL_MENU, PAN_ID_START_ALL_PIN, PAN_ID_START_ALL_VIEW, PAN_ID_START_ALPHA,
    PAN_ID_START_DISMISS, PAN_ID_START_FDEL, PAN_ID_START_FILES, PAN_ID_START_FILTER, PAN_ID_START_FITEM,
    PAN_ID_START_FOLDER, PAN_ID_START_FOLDER_ADD, PAN_ID_START_FOLDER_BACK, PAN_ID_START_FOLDER_CLOSE,
    PAN_ID_START_FOLDER_RENAME, PAN_ID_START_FOOT_DL, PAN_ID_START_FOOT_DOCS, PAN_ID_START_FOOT_EXP,
    PAN_ID_START_FOOT_PIC, PAN_ID_START_GEAR, PAN_ID_START_HOME, PAN_ID_START_LOCK, PAN_ID_START_NL,
    PAN_ID_START_NOTE_NEW, PAN_ID_START_NOTE_OPEN, PAN_ID_START_OFF, PAN_ID_START_OPEN, PAN_ID_START_PHONE,
    PAN_ID_START_PIN, PAN_ID_START_PIN_ADD, PAN_ID_START_PIN_EXPAND, PAN_ID_START_PMENU, PAN_ID_START_POWER,
    PAN_ID_START_QL_ADD, PAN_ID_START_QL_DEL, PAN_ID_START_QL_EDIT, PAN_ID_START_QL_OPEN, PAN_ID_START_Q_CLEAR,
    PAN_ID_START_REC, PAN_ID_START_RES, PAN_ID_START_RESTART, PAN_ID_START_SIDE_COLLAPSE, PAN_ID_START_SIDE_TAB,
    PAN_ID_START_SLEEP, PAN_ID_START_UPD_OFF, PAN_ID_START_UPD_RESTART, PAN_ID_START_USER, PAN_ID_START_VIEW_MODE,
    PAN_ID_START_WINDOWS, PAN_ID_START_YES,
};
use super::query::{w12_query_classify, w12_url_encode};
use super::pan_uri;
use super::all_apps::{filtered_all_indices, st_all_app_open, st_all_len, toggle_pin_all_row};
use super::commands::{PALETTE_CMDS, admin_keys, place_typed, run_palette_cmd, st_run_command};
use super::context_menu::start_context_menu_for_all_idx;
use super::folders::{
    add_item_to_open_folder_interactive, create_folder_interactive, open_folder_item, remove_item_from_open_folder,
    rename_open_folder_interactive,
};
use super::home::start_reset;
use super::index::st_idx_target;
use super::notes::{add_note_interactive, load_notes_cache, notes_path};
use super::power::start_power_do;
use super::quick_links::{
    add_quick_link_interactive, expand_env_str, open_quick_link, open_quick_links_editor, remove_quick_link,
};
use super::file_search;
use super::results::{
    START_HITS, START_MAXQ, ST_HIT_APP_LIST, ST_HIT_CALC, ST_HIT_CMD, ST_HIT_FILE, ST_HIT_SETTING, StHit, st_clip_units,
    st_query_string,
};
use super::scroll::all_scroll_to;
use super::settings_pages::ST_SETTINGS;
use super::state::START;
use super::usage::{Thing, opened};

/// Opens a file or folder from the results.
fn st_open_file_hit(idx: i32) {
    // Copy first: pan_uri closes the panel.
    let Some(path) = file_search::row(idx).map(|r| r.path) else { return };
    let query = st_query_string();
    let mut typed: &str = &query;
    let _ = w12_query_classify(&query, Some(&mut typed));
    opened(Thing::File(&path), typed);
    let wide = to_wide_z(&path);
    // SAFETY: GetFileAttributesW only reads the attributes for a string with NUL.
    let attr = unsafe { GetFileAttributesW(pcw(&wide)) };
    if SHELL_MODE.get() && attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
        panel_close();
        crate::shell::open::open_folder_window(&path);
        return;
    }
    pan_uri(&path);
}

/// Opens result `k`. `k == n` is the web search row.
pub(super) fn st_open_hit(k: i32) {
    let n = START.found.count.get();
    if k < 0 || k > n {
        return;
    }
    if k == n {
        // The web row: the query without its prefix becomes a search URL.
        let query = st_query_string();
        let mut rest: &str = &query;
        let _ = w12_query_classify(&query, Some(&mut rest));
        if rest.is_empty() {
            return;
        }
        let mut enc = [0u8; START_MAXQ as usize * 9 + 16];
        if w12_url_encode(rest, &mut enc) < 0 {
            return;
        }
        let enc_len = enc.iter().position(|&b| b == 0).unwrap_or(enc.len());
        let base = ini_string("search", "web", "https://www.google.com/search?q=", 511);
        let uri = st_clip_units(&format!("{base}{}", String::from_utf8_lossy(&enc[..enc_len])), 1099);
        pan_uri(&uri);
        return;
    }
    let h: StHit = match START.found.hits.borrow().get(k as usize) {
        Some(h) => *h,
        None => return,
    };
    match h.kind {
        ST_HIT_APP_LIST => {
            let name = APPS.borrow().get(h.reference.max(0) as usize).map(|a| a.name.clone());
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                opened(Thing::Program(&name), &st_query_string());
            }
            start_pick(h.reference);
        }
        ST_HIT_SETTING => {
            if let Some(s) = ST_SETTINGS.get(h.reference as usize) {
                opened(Thing::Setting(s.uri), &st_query_string());
                pan_uri(s.uri);
            }
        }
        ST_HIT_FILE => st_open_file_hit(h.reference),
        ST_HIT_CALC => {
            // The result without "= " is copied to the clipboard, then Start closes.
            let calc = START.found.sum.borrow().clone();
            let value = st_clip_units(calc.strip_prefix("= ").unwrap_or(calc.as_str()), 63);
            aether_core::clipboard::set_text(MSG.get(), &value);
            panel_close();
        }
        ST_HIT_CMD => {
            if h.reference > 0 {
                if let Some(cmd) = PALETTE_CMDS.get((h.reference - 1) as usize) {
                    run_palette_cmd(cmd.id);
                }
                return;
            }
            let query = st_query_string();
            let mut rest: &str = &query;
            let _ = w12_query_classify(&query, Some(&mut rest));
            if place_typed(rest).is_some() {
                return st_run_command(&format!("\"{}\"", rest.trim().trim_matches('"')));
            }
            st_run_command(rest);
        }
        _ => {
            let hit = START.index.borrow().get(h.reference as usize).map(|e| (e.name.clone(), e.id.clone()));
            if let Some((name, id)) = hit {
                let target = st_clip_units(&st_idx_target(&id), 599);
                let admin = admin_keys();
                opened(Thing::Program(&name), &st_query_string());
                panel_close();
                if admin {
                    crate::shell::elevate::item(&target, &name, "");
                } else if !aether_shell_core::programs::apps::open_builtin_by_name(&name) {
                    crate::shell::open::shell_open(&target);
                }
            }
        }
    }
}

/// Closes the panel, then starts program `ai`.
pub(super) fn start_pick(ai: i32) {
    if ai < 0 || ai >= crate::features::dock::parts::apps_count() {
        return;
    }
    panel_close();
    crate::features::dock::clicks::click_app(ai, false);
}

pub fn start_activate(id: i32) {
    if START.power.menu.get() != 0 {
        if id == PAN_ID_START_SLEEP {
            start_power_do(1);
        } else if id == PAN_ID_START_RESTART {
            START.power.menu.set(2);
        } else if id == PAN_ID_START_OFF {
            START.power.menu.set(3);
        } else if id == PAN_ID_START_UPD_RESTART {
            START.power.menu.set(5);
        } else if id == PAN_ID_START_UPD_OFF {
            START.power.menu.set(6);
        } else if id == PAN_ID_START_WINDOWS {
            START.power.menu.set(0);
            panel_close();
            aether_shell_core::takeover::to_windows::ask();
        } else if id == PAN_ID_START_YES {
            start_power_do(START.power.menu.get());
        } else if id != PAN_ID_START_PMENU {
            START.power.menu.set(0);
        }
        return;
    }

    // Inline Folder Popup modal intercepts clicks when open.
    if START.folders.open.get() >= 0 {
        if id == PAN_ID_START_FOLDER_CLOSE || id == PAN_ID_START_DISMISS {
            START.folders.open.set(-1);
            return;
        }
        if id == PAN_ID_START_FOLDER_RENAME {
            rename_open_folder_interactive();
            return;
        }
        if id == PAN_ID_START_FOLDER_ADD {
            add_item_to_open_folder_interactive();
            return;
        }
        if (PAN_ID_START_FDEL..PAN_ID_START_FDEL + 32).contains(&id) {
            remove_item_from_open_folder((id - PAN_ID_START_FDEL) as usize);
            return;
        }
        if (PAN_ID_START_FITEM..PAN_ID_START_FITEM + 32).contains(&id) {
            let fi = START.folders.open.get() as usize;
            let ii = (id - PAN_ID_START_FITEM) as usize;
            let name = START.folders.list.borrow().get(fi).and_then(|f| f.items.get(ii)).cloned();
            START.folders.open.set(-1);
            if let Some(n) = name {
                open_folder_item(&n);
            }
            return;
        }
        if id != PAN_ID_START_FOLDER_BACK {
            START.folders.open.set(-1);
        }
        return;
    }

    if id == PAN_ID_START_Q_CLEAR {
        start_reset();
        return;
    }
    if id == PAN_ID_START_LOCK {
        panel_close();
        let _ = unsafe { LockWorkStation() };
        return;
    }
    if id == PAN_ID_START_FOOT_EXP {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%"));
        return;
    }
    if id == PAN_ID_START_FOOT_DOCS {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Documents"));
        return;
    }
    if id == PAN_ID_START_FOOT_DL {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Downloads"));
        return;
    }
    if id == PAN_ID_START_FOOT_PIC {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Pictures"));
        return;
    }
    if id == PAN_ID_START_SIDE_COLLAPSE {
        START.hub.collapsed.set(!START.hub.collapsed.get());
        return;
    }
    if (PAN_ID_START_SIDE_TAB..PAN_ID_START_SIDE_TAB + 3).contains(&id) {
        START.hub.tab.set(id - PAN_ID_START_SIDE_TAB);
        if id - PAN_ID_START_SIDE_TAB == 1 {
            load_notes_cache();
        }
        return;
    }
    if id == PAN_ID_START_PIN_ADD {
        create_folder_interactive();
        return;
    }
    if id == PAN_ID_START_PIN_EXPAND {
        START.pinned_open.set(!START.pinned_open.get());
        return;
    }
    if id == PAN_ID_START_ALL_VIEW {
        all_scroll_to(START.all_top.get().round() as i32);
        return;
    }
    if id == PAN_ID_START_HOME {
        all_scroll_to(0);
        return;
    }
    if (PAN_ID_START_VIEW_MODE..PAN_ID_START_VIEW_MODE + 3).contains(&id) {
        START.view.set(id - PAN_ID_START_VIEW_MODE);
        return;
    }
    if (PAN_ID_START_FILTER..PAN_ID_START_FILTER + 4).contains(&id) {
        START.filter.set(id - PAN_ID_START_FILTER);
        return;
    }
    if (PAN_ID_START_FOLDER..PAN_ID_START_FOLDER + 32).contains(&id) {
        START.folders.open.set(id - PAN_ID_START_FOLDER);
        return;
    }
    if id == PAN_ID_START_NOTE_NEW {
        add_note_interactive();
        return;
    }
    if id == PAN_ID_START_NOTE_OPEN {
        panel_close();
        let path = notes_path();
        if !std::path::Path::new(&path).is_file() {
            aether_core::save::keep(&path, "");
        }
        if !aether_shell_core::programs::apps::edit_text(&path) {
            crate::shell::open::shell_open(&path);
        }
        return;
    }
    if (PAN_ID_START_ALPHA..PAN_ID_START_ALPHA + 26).contains(&id) {
        let letter = id - PAN_ID_START_ALPHA;
        let target = char::from(b'A' + letter as u8);
        let filtered = filtered_all_indices();
        let meta = START.all_rows.borrow();
        let mut pos = 0usize;
        for (idx_f, &orig_i) in filtered.iter().enumerate() {
            if let Some(m) = meta.get(orig_i as usize) {
                if m.group_ch >= target {
                    pos = idx_f;
                    break;
                }
            }
        }
        drop(meta);
        let row_step = sf(40.0);
        let dst = START.all_top.get() + pos as f32 * row_step;
        all_scroll_to(dst.round() as i32);
        return;
    }
    if id >= PAN_ID_START_ALL_MENU && id - PAN_ID_START_ALL_MENU < st_all_len() {
        let idx = id - PAN_ID_START_ALL_MENU;
        let _ = start_context_menu_for_all_idx(PAN.get(), idx);
        return;
    }
    if id >= PAN_ID_START_ALL_PIN && id - PAN_ID_START_ALL_PIN < st_all_len() {
        toggle_pin_all_row(id - PAN_ID_START_ALL_PIN);
        return;
    }
    if id >= PAN_ID_START_ALL_APP && id - PAN_ID_START_ALL_APP < st_all_len() {
        st_all_app_open(id - PAN_ID_START_ALL_APP);
        return;
    }
    if id == PAN_ID_START_POWER {
        START.power.update_ready.set(aether_core::pe_info::update_reboot_ready());
        START.power.menu.set(1);
        return;
    }
    if id == PAN_ID_START_QL_ADD {
        add_quick_link_interactive();
        return;
    }
    if id == PAN_ID_START_QL_EDIT {
        open_quick_links_editor();
        return;
    }
    if (PAN_ID_START_QL_OPEN..PAN_ID_START_QL_OPEN + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_OPEN) as usize;
        let target = START.links.borrow().get(idx).map(|it| it.target.clone());
        if let Some(t) = target {
            open_quick_link(&t);
        }
        return;
    }
    if (PAN_ID_START_QL_DEL..PAN_ID_START_QL_DEL + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_DEL) as usize;
        remove_quick_link(idx);
        return;
    }
    if id == PAN_ID_START_NL {
        let exe = START.phone.exe.borrow().clone();
        if !exe.is_empty() {
            pan_uri(&exe);
        } else {
            pan_uri("ms-settings:mobile-devices");
        }
        return;
    }
    if id == PAN_ID_START_PHONE {
        pan_uri("ms-settings:mobile-devices");
        return;
    }
    if id == PAN_ID_START_GEAR {
        pan_uri("ms-settings:");
        return;
    }
    if id == PAN_ID_START_USER {
        pan_uri("ms-settings:yourinfo");
        return;
    }
    if id >= PAN_ID_START_PIN && id < PAN_ID_START_PIN + MAXAPPS {
        start_pick(id - PAN_ID_START_PIN);
    } else if id >= PAN_ID_START_REC && id < PAN_ID_START_REC + MAXAPPS {
        start_pick(id - PAN_ID_START_REC);
    } else if id == PAN_ID_START_FILES {
        st_open_hit(START.found.count.get());
    } else if id == PAN_ID_START_OPEN {
        st_open_hit(START.found.selected.get());
    } else if id >= PAN_ID_START_RES && id < PAN_ID_START_RES + START_HITS {
        st_open_hit(id - PAN_ID_START_RES);
    }
}
