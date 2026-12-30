//! Folders of pinned programs.

use aether_shell_rt::bar::PAN;
use aether_shell_rt::drawing::{TF_SC, TF_T2, TF_XSC, fill_rr, rgba, stroke_rr, text};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::mica::surface;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::DIR;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{sf, w12_invalidate};
use crate::features::panel_area::{pan_hit, pan_hover};
use crate::features::panel_area::ids::{
    PAN_HOV, PAN_ID_START_DISMISS, PAN_ID_START_FDEL, PAN_ID_START_FITEM, PAN_ID_START_FOLDER, PAN_ID_START_FOLDER_ADD,
    PAN_ID_START_FOLDER_BACK, PAN_ID_START_FOLDER_CLOSE, PAN_ID_START_FOLDER_RENAME,
};
use super::pan_uri;
use super::icons::draw_resolved_icon;
use super::open::start_pick;
use super::quick_links::open_quick_link;
use super::state::START;

/// Folders of pinned programs.
pub(super) struct FolderState {
    /// Currently open Pin Folder index (-1 = closed).
    pub(super) open: Cell<i32>,
    pub(super) list: RefCell<Vec<PinFolder>>,
}

impl FolderState {
    pub(super) const fn new() -> Self {
        Self {
            open: Cell::new(-1),
            list: RefCell::new(Vec::new()),
        }
    }
}

#[derive(Clone)]
pub(super) struct PinFolder {
    pub(super) name: String,
    /// Indices or display names / exes of apps stored in the folder (matched against APPS / START.index).
    pub(super) items: Vec<String>,
}

fn pin_folders_path() -> String {
    format!("{}\\start-folders.ini", DIR.borrow())
}

/// A list of Start could not be read or written: said to the person, because the change is not there.
pub(super) fn list_not_saved(what: &str) {
    log(&format!("start: not saved: {what}"));
    crate::shell::popups::message("Not saved: the file is in use. Please try again", 0xE7BA, true, 4000);
}

/// As many groups, and apps in a group, as can be clicked.
const GROUP_MAX: usize = 32;

/// False: see `load_quick_links`.
pub(super) fn load_pin_folders() -> bool {
    let text = match aether_core::ini::read_text(std::path::Path::new(&pin_folders_path())) {
        Ok(t) => t,
        Err(e) => {
            log(&format!("start: the groups can't be read now: {e}"));
            return false;
        }
    };
    if let Some(text) = text {
        let mut out = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some((name, rest)) = line.split_once('|') {
                let name = name.trim();
                if name.is_empty() {
                    continue;
                }
                let items: Vec<String> = rest
                    .split(';')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                out.push(PinFolder { name: name.to_string(), items });
            }
        }
        *START.folders.list.borrow_mut() = out;
        return true;
    }
    // Seed Smart Auto-Categorized Pin Groups automatically when `start-folders.ini` does not exist yet.
    let categories: &[(&str, &[&str])] = &[
        ("Development", &["visual studio", "vscode", "code", "terminal", "powershell", "git", "command prompt", "docker", "rust", "cursor", "windsurf"]),
        ("Internet", &["chrome", "edge", "firefox", "brave", "zen", "opera", "vivaldi", "arc", "discord", "telegram", "slack", "whatsapp"]),
        ("Media", &["media player", "photos", "spotify", "vlc", "obs", "audacity", "gimp", "blender", "capcut", "davinci"]),
        ("Office", &["word", "excel", "powerpoint", "onenote", "outlook", "libreoffice", "notion", "obsidian", "notepad"]),
        ("Games", &["steam", "epic games", "xbox", "riot", "ea app", "ubisoft", "gog", "minecraft", "battle.net"]),
    ];
    let idx = START.index.borrow();
    let mut seeded = Vec::new();
    for &(cat_name, kws) in categories {
        let mut group_items: Vec<String> = Vec::new();
        for kw in kws {
            if let Some(e) = idx.iter().find(|e| e.name.to_ascii_lowercase().contains(kw)) {
                if !group_items.iter().any(|x| x.eq_ignore_ascii_case(&e.name)) {
                    group_items.push(e.name.clone());
                }
                if group_items.len() >= 4 {
                    break;
                }
            }
        }
        if group_items.len() >= 2 {
            seeded.push(PinFolder { name: cat_name.into(), items: group_items });
            if seeded.len() >= 4 {
                break;
            }
        }
    }
    drop(idx);
    *START.folders.list.borrow_mut() = seeded;
    true
}

fn save_pin_folders(folders: &[PinFolder]) {
    let mut out = String::from("# AetherRS Start Pin Folders (Name|App1;App2;App3)\r\n");
    for f in folders {
        out.push_str(&format!("{}|{}\r\n", f.name, f.items.join(";")));
    }
    if let Err(e) = aether_core::ini::write_text(std::path::Path::new(&pin_folders_path()), &out) {
        list_not_saved(&format!("groups: {e}"));
    }
}

pub(super) fn create_folder_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(name) = crate::app_frame::prompt_text(
        owner,
        "Create Pin Folder",
        "Folder name (e.g. Development, Media, Work):",
        "",
    ) else {
        return;
    };
    let name = name.trim().replace(['|', ';'], "");
    if name.is_empty() {
        return;
    }
    let Some(apps_str) = crate::app_frame::prompt_text(
        owner,
        "Apps in Folder",
        "App names separated by commas (e.g. Terminal, Notepad, Calculator):",
        "",
    ) else {
        return;
    };
    let items: Vec<String> = apps_str
        .split(',')
        .map(|s| s.trim().replace(['|', ';'], ""))
        .filter(|s| !s.is_empty())
        .take(GROUP_MAX)
        .collect();
    if !load_pin_folders() {
        return list_not_saved("groups");
    }
    if START.folders.list.borrow().len() >= GROUP_MAX {
        return crate::shell::popups::message("There is room for 32 groups. Remove one first", 0xE7BA, false, 4000);
    }
    let mut folders = START.folders.list.borrow().clone();
    folders.push(PinFolder { name, items });
    save_pin_folders(&folders);
    *START.folders.list.borrow_mut() = folders;
}

pub(super) fn rename_open_folder_interactive() {
    let fi = START.folders.open.get();
    if fi < 0 {
        return;
    }
    let cur = START.folders.list.borrow().get(fi as usize).map(|f| f.name.clone()).unwrap_or_default();
    let owner = PAN.get();
    panel_close();
    let Some(name) = crate::app_frame::prompt_text(owner, "Rename Folder", "New folder name:", &cur) else {
        return;
    };
    let name = name.trim().replace(['|', ';'], "");
    if name.is_empty() {
        return;
    }
    let mut folders = START.folders.list.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        f.name = name;
        save_pin_folders(&folders);
        *START.folders.list.borrow_mut() = folders;
    }
}

pub(super) fn add_item_to_open_folder_interactive() {
    let fi = START.folders.open.get();
    if fi < 0 {
        return;
    }
    let owner = PAN.get();
    panel_close();
    let Some(app_name) = crate::app_frame::prompt_text(
        owner,
        "Add App to Folder",
        "Enter an app name (e.g. Visual Studio Code, Terminal, Calculator):",
        "",
    ) else {
        return;
    };
    let app_name = app_name.trim().replace(['|', ';'], "");
    if app_name.is_empty() {
        return;
    }
    let mut folders = START.folders.list.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        if f.items.len() >= GROUP_MAX {
            return crate::shell::popups::message("This group is full: 32 apps", 0xE7BA, false, 4000);
        }
        if !f.items.iter().any(|x| x.eq_ignore_ascii_case(&app_name)) {
            f.items.push(app_name);
            save_pin_folders(&folders);
            *START.folders.list.borrow_mut() = folders;
        }
    }
}

pub(super) fn remove_item_from_open_folder(item_idx: usize) {
    let fi = START.folders.open.get();
    if fi < 0 {
        return;
    }
    let mut folders = START.folders.list.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        if item_idx < f.items.len() {
            f.items.remove(item_idx);
            if f.items.is_empty() {
                folders.remove(fi as usize);
                START.folders.open.set(-1);
            }
            save_pin_folders(&folders);
            *START.folders.list.borrow_mut() = folders;
            if !PAN.get().0.is_null() {
                let _ = w12_invalidate(PAN.get(), None, false);
            }
        }
    }
}

/// Resolve a folder item name to either an APPS index (`Ok(ai)`) or a START.index index (`Err(idx)`).
pub(super) fn resolve_folder_item(name: &str) -> Option<Result<i32, i32>> {
    let low = name.to_ascii_lowercase();
    {
        let apps = APPS.borrow();
        if let Some(pos) = apps.iter().position(|a| a.name.to_ascii_lowercase() == low) {
            return Some(Ok(pos as i32));
        }
        if let Some(pos) = apps.iter().position(|a| a.name.to_ascii_lowercase().contains(&low)) {
            return Some(Ok(pos as i32));
        }
    }
    let idx = START.index.borrow();
    if let Some(pos) = idx.iter().position(|e| e.name.to_ascii_lowercase() == low) {
        return Some(Err(pos as i32));
    }
    if let Some(pos) = idx.iter().position(|e| e.name.to_ascii_lowercase().contains(&low)) {
        return Some(Err(pos as i32));
    }
    None
}

pub(super) fn open_folder_item(name: &str) {
    match resolve_folder_item(name) {
        Some(Ok(ai)) => start_pick(ai),
        Some(Err(ix)) => {
            let uri = {
                let list = START.index.borrow();
                list.get(ix as usize).map(|e| format!("shell:AppsFolder\\{}", e.id))
            };
            if let Some(u) = uri {
                panel_close();
                pan_uri(&u);
            }
        }
        None => {
            open_quick_link(name);
        }
    }
}

/// Custom 2x2 Pin Folder tile with mini frosted 2x2 icon preview container.
pub(super) fn start_folder_cell(fi: usize, folder: &PinFolder, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(12.0), PAN_ID_START_FOLDER + fi as i32);
    let box_sz = sf(44.0);
    let cx = (x0 + x1) * 0.5;
    let bx0 = cx - box_sz * 0.5;
    let by0 = y0 + sf(6.0);
    fill_rr(bx0, by0, bx0 + box_sz, by0 + box_sz, sf(11.0), p.chip, 1.0);
    stroke_rr(bx0, by0, bx0 + box_sz, by0 + box_sz, sf(11.0), p.sep, 1.0, sf(1.0));
    let mini = sf(15.0);
    let pad = sf(5.0);
    let gap = sf(4.0);
    for (k, item) in folder.items.iter().take(4).enumerate() {
        let col = (k % 2) as f32;
        let row = (k / 2) as f32;
        draw_resolved_icon(item, bx0 + pad + col * (mini + gap), by0 + pad + row * (mini + gap), mini, 1.0);
    }
    text(
        crate::lang::keep(&folder.name),
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        by0 + box_sz + sf(4.0),
        x1 - sf(3.0),
        y1 - sf(3.0),
        p.text,
        1.0,
    );
}

pub(super) fn start_folder_popup_draw(w: f32, h: f32, m: f32, lx1: f32) {
    let fi = START.folders.open.get();
    if fi < 0 {
        return;
    }
    let Some(folder) = START.folders.list.borrow().get(fi as usize).cloned() else {
        START.folders.open.set(-1);
        return;
    };
    let p = PALETTE.borrow();
    // Dim backdrop
    fill_rr(0.0, 0.0, w, h, sf(16.0), rgba(0, 0, 0, 0.42), 1.0);
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);

    let rows = ((folder.items.len().max(1) + 3) / 4).min(4) as f32;
    let pw = sf(372.0).min(lx1 - m);
    let ph = sf(56.0) + rows * sf(82.0) + sf(34.0);
    let cx = (m + lx1) * 0.5;
    let l = (cx - pw * 0.5).max(m);
    let t = (h * 0.44 - ph * 0.5).max(sf(68.0));
    let r = l + pw;
    let b = t + ph;

    for i in 0..5 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(4.0), r + e, b + e + sf(4.0), sf(16.0) + e, p.shadow, 0.1);
    }
    surface(l, t, r, b, sf(16.0), p.panel);
    stroke_rr(l, t, r, b, sf(16.0), p.accent, 0.45, sf(1.2));
    pan_hit(l, t, r, b, PAN_ID_START_FOLDER_BACK);

    // Header: editable folder title + "+ Add" pill + "×" close
    let hdr_y0 = t + sf(12.0);
    let hdr_y1 = hdr_y0 + sf(30.0);
    let close_x0 = r - sf(12.0) - sf(28.0);
    let add_x0 = close_x0 - sf(6.0) - sf(64.0);
    pan_hover(l + sf(14.0), hdr_y0, add_x0 - sf(6.0), hdr_y1, sf(8.0), PAN_ID_START_FOLDER_RENAME);
    text(crate::lang::keep(&folder.name), TF_T2.borrow().as_ref(), l + sf(18.0), hdr_y0, add_x0 - sf(8.0), hdr_y1, p.text, 1.0);

    fill_rr(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), p.accent_soft, 1.0);
    stroke_rr(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), p.accent, 0.6, sf(1.0));
    pan_hover(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), PAN_ID_START_FOLDER_ADD);
    text("+ Add", TF_XSC.borrow().as_ref(), add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), p.text, 1.0);

    pan_hover(close_x0, hdr_y0 + sf(1.0), r - sf(12.0), hdr_y1 - sf(1.0), sf(14.0), PAN_ID_START_FOLDER_CLOSE);
    text("\u{00D7}", TF_SC.borrow().as_ref(), close_x0, hdr_y0 + sf(1.0), r - sf(12.0), hdr_y1 - sf(1.0), p.sub, 1.0);

    fill_rr(l + sf(14.0), hdr_y1 + sf(6.0), r - sf(14.0), hdr_y1 + sf(7.0), 0.0, p.sep, 1.0);

    // 4-column borderless app grid
    let gy0 = hdr_y1 + sf(12.0);
    let pad = sf(14.0);
    let gap = sf(6.0);
    let cw = (pw - pad * 2.0 - gap * 3.0) / 4.0;
    let ch = sf(76.0);
    for (k, item) in folder.items.iter().take(16).enumerate() {
        let col = (k % 4) as f32;
        let row = (k / 4) as f32;
        let x0 = l + pad + col * (cw + gap);
        let y0 = gy0 + row * (ch + gap);
        let x1 = x0 + cw;
        let y1 = y0 + ch;
        let fid = PAN_ID_START_FITEM + k as i32;
        let did = PAN_ID_START_FDEL + k as i32;
        let hovered = PAN_HOV.get() == fid || PAN_HOV.get() == did;
        pan_hover(x0, y0, x1, y1, sf(10.0), fid);
        draw_resolved_icon(item, (x0 + x1) * 0.5 - sf(16.0), y0 + sf(10.0), sf(32.0), 1.0);
        text(crate::lang::keep(item), TF_XSC.borrow().as_ref(), x0 + sf(2.0), y0 + sf(48.0), x1 - sf(2.0), y1 - sf(4.0), p.text, 1.0);
        // Hover remove pill top-right
        let dx0 = x1 - sf(18.0);
        let dy1 = y0 + sf(18.0);
        if hovered {
            fill_rr(dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, sf(8.0), p.chip_hover, 1.0);
            pan_hover(dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, sf(8.0), did);
            text("\u{00D7}", TF_XSC.borrow().as_ref(), dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, p.sub, 1.0);
        }
    }

    // Footer hint
    text(
        "Click \u{00D7} on hover to remove  \u{00B7}  Click title to rename  \u{00B7}  Esc to close",
        TF_XSC.borrow().as_ref(),
        l + sf(12.0),
        b - sf(26.0),
        r - sf(12.0),
        b - sf(8.0),
        p.sub2,
        1.0,
    );
}
