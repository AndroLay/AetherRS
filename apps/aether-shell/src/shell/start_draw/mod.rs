//! Measures, lays out, and draws the unified Start Menu, handling keyboard, mouse, smooth scrolling,
//! custom 2x2 Pin Folders, filterable All Apps (Category / Grid / List A-Z), collapsible right Hub
//! (Phone / Notes / Files), and Quick-Folder Footer bar.
use super::prelude::*;
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ACCESS_MASK, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN,
    EXIT_WINDOWS_FLAGS, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
    SHTDN_REASON_MINOR_OTHER, SHUTDOWN_REASON,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::{GetUserNameW, MulDiv};

/// The number of pinned programs last time.
static START_LAST_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

// ---------------------------------------------------------------------------
// Start UI State (Unified View, Filters, Pin Folders, Collapsible Hub)
// ---------------------------------------------------------------------------

/// View mode for the All section: 0 = Category, 1 = Grid, 2 = List A-Z (default).
static ST_VIEW_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(2));
/// Filter chip for the All section: 0 = All, 1 = AetherRS, 2 = Apps, 3 = Tools.
static ST_FILTER_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Right Hub active tab: 0 = Phone (NectarLink), 1 = Notes, 2 = Files (Quick Access).
static ST_SIDE_TAB: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// Whether the right Hub is collapsed to give full width to the left column.
static ST_SIDE_COLLAPSED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Whether Pinned grid shows all pinned items (true) or compact 2 rows (false).
static ST_PIN_EXPANDED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Currently open Pin Folder index (-1 = closed).
static ST_OPEN_FOLDER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// Total scrollable height of the unified left column (updated on draw).
static ST_UNIFIED_TOTAL_H: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
/// Visible viewport height of the unified left column (updated on draw).
static ST_UNIFIED_VIEW_H: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(400.0));
/// Y offset (in content space) where the All list begins, for A-Z jumps & Show all.
static ST_UNIFIED_ALL_Y: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(360.0));

#[derive(Clone)]
struct QuickLinkItem {
    label: String,
    target: String,
    glyph: u16,
}

#[derive(Clone)]
struct PinFolder {
    name: String,
    /// Indices or display names / exes of apps stored in the folder (matched against APPS / ST_IDX).
    items: Vec<String>,
}

static ST_QL_ITEMS: SyncCell<RefCell<Vec<QuickLinkItem>>> = SyncCell::new(RefCell::new(Vec::new()));
static ST_FOLDERS: SyncCell<RefCell<Vec<PinFolder>>> = SyncCell::new(RefCell::new(Vec::new()));
static ST_NOTES_CACHE: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

// Pinned app drag-and-drop reorder state (`0.8.0`).
static ST_PIN_DRAG_AI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static ST_PIN_DRAG_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_PIN_DRAG_PT0: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
static ST_PIN_DRAG_CUR: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
static ST_PIN_DRAG_OVER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

pub fn start_pin_drag_active() -> bool {
    ST_PIN_DRAG_AI.get() >= 0
}

pub fn start_pin_drag_down(ai: i32, x: i32, y: i32) {
    ST_PIN_DRAG_AI.set(ai);
    ST_PIN_DRAG_ON.set(false);
    ST_PIN_DRAG_PT0.set(POINT { x, y });
    ST_PIN_DRAG_CUR.set(POINT { x, y });
    ST_PIN_DRAG_OVER.set(-1);
}

pub fn start_pin_drag_move(x: i32, y: i32, hit_id: i32) -> bool {
    let ai = ST_PIN_DRAG_AI.get();
    if ai < 0 {
        return false;
    }
    let p0 = ST_PIN_DRAG_PT0.get();
    ST_PIN_DRAG_CUR.set(POINT { x, y });
    if !ST_PIN_DRAG_ON.get() {
        let thresh = s(6.0).max(5);
        if (x - p0.x).abs() >= thresh || (y - p0.y).abs() >= thresh {
            ST_PIN_DRAG_ON.set(true);
        }
    }
    if ST_PIN_DRAG_ON.get() {
        let over = if hit_id >= PAN_ID_START_PIN && hit_id < PAN_ID_START_PIN + MAXAPPS {
            let candidate = hit_id - PAN_ID_START_PIN;
            if candidate != ai { candidate } else { -1 }
        } else {
            -1
        };
        ST_PIN_DRAG_OVER.set(over);
        return true;
    }
    false
}

/// Finish a Pinned drag; returns `true` when an actual drag happened (caller should NOT launch the app).
pub fn start_pin_drag_up(hit_id: i32) -> bool {
    let src_ai = ST_PIN_DRAG_AI.replace(-1);
    let was_drag = ST_PIN_DRAG_ON.replace(false);
    let last_over = ST_PIN_DRAG_OVER.replace(-1);
    if !was_drag || src_ai < 0 {
        return false;
    }
    let dst_ai = if hit_id >= PAN_ID_START_PIN && hit_id < PAN_ID_START_PIN + MAXAPPS {
        hit_id - PAN_ID_START_PIN
    } else {
        last_over
    };
    if dst_ai >= 0 && dst_ai != src_ai {
        let mut order: Vec<i32> = ST_PIN.borrow().clone();
        if let (Some(from_i), Some(to_i)) = (
            order.iter().position(|&x| x == src_ai),
            order.iter().position(|&x| x == dst_ai),
        ) {
            let moved = order.remove(from_i);
            order.insert(to_i, moved);
            {
                let mut apps = APPS.borrow_mut();
                for (slot, &ai) in order.iter().enumerate() {
                    if let Some(a) = apps.get_mut(ai as usize) {
                        a.spin = (slot + 1) as i32;
                    }
                }
            }
            *ST_PIN.borrow_mut() = order;
            save_apps();
        }
    }
    true
}

pub fn start_pin_drag_cancel() {
    ST_PIN_DRAG_AI.set(-1);
    ST_PIN_DRAG_ON.set(false);
    ST_PIN_DRAG_OVER.set(-1);
}

fn quick_links_path() -> String {
    format!("{}\\start-links.ini", DIR.borrow())
}

fn pin_folders_path() -> String {
    format!("{}\\start-folders.ini", DIR.borrow())
}

fn notes_path() -> String {
    format!("{}\\notch-notes.txt", DIR.borrow())
}

fn default_quick_links() -> Vec<QuickLinkItem> {
    vec![
        QuickLinkItem { label: "Documents".into(), target: "%USERPROFILE%\\Documents".into(), glyph: 0xE8B7 },
        QuickLinkItem { label: "Downloads".into(), target: "%USERPROFILE%\\Downloads".into(), glyph: 0xE896 },
        QuickLinkItem { label: "Pictures".into(), target: "%USERPROFILE%\\Pictures".into(), glyph: 0xEB9F },
        QuickLinkItem { label: "Terminal".into(), target: "wt.exe".into(), glyph: 0xE756 },
        QuickLinkItem { label: "Task Manager".into(), target: "aethertaskmgr.exe".into(), glyph: 0xE9D9 },
        QuickLinkItem { label: "AetherRS Settings".into(), target: "aethersettings.exe".into(), glyph: 0xE713 },
    ]
}

fn guess_ql_glyph(target: &str) -> u16 {
    let low = target.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        0xE774
    } else if low.starts_with("ms-settings:") || low.contains("settings") {
        0xE713
    } else if low.contains("wt.exe") || low.contains("powershell") || low.contains("cmd") || low.contains("pwsh") {
        0xE756
    } else if low.ends_with(".exe") {
        0xE71D
    } else {
        0xE8B7
    }
}

/// False when the file is there but can't be read: the list stays as it was, and nothing may be saved over the file.
fn load_quick_links() -> bool {
    let items = match aether_core::ini::read_text(std::path::Path::new(&quick_links_path())) {
        Ok(Some(text)) => text.lines().filter_map(quick_link_of).collect(),
        Ok(None) => default_quick_links(),
        Err(e) => {
            log(&format!("start: the shortcuts can't be read now: {e}"));
            return false;
        }
    };
    *ST_QL_ITEMS.borrow_mut() = items;
    true
}

fn quick_link_of(line: &str) -> Option<QuickLinkItem> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', ';', '[']) {
        return None;
    }
    let mut parts = line.splitn(3, '|').map(str::trim);
    let (label, target) = (parts.next()?, parts.next()?);
    if label.is_empty() || target.is_empty() {
        return None;
    }
    let glyph = parts.next().and_then(|g| u16::from_str_radix(g.trim_start_matches("0x"), 16).ok()).unwrap_or_else(|| guess_ql_glyph(target));
    Some(QuickLinkItem { label: label.to_string(), target: target.to_string(), glyph })
}

/// A list of Start could not be read or written: said to the person, because the change is not there.
fn list_not_saved(what: &str) {
    log(&format!("start: not saved: {what}"));
    super::popups::message("Not saved: the file is in use. Please try again", 0xE7BA, true, 4000);
}

fn save_quick_links(items: &[QuickLinkItem]) {
    let mut out = String::from(
        "# AetherRS Start Quick Access shortcuts (one per line: Label|Target|GlyphHex)\r\n\
         # Targets can be folder paths, %USERPROFILE%\\..., executables, or https:// URLs.\r\n",
    );
    for it in items {
        out.push_str(&format!("{}|{}|{:04X}\r\n", it.label, it.target, it.glyph));
    }
    if let Err(e) = aether_core::ini::write_text(std::path::Path::new(&quick_links_path()), &out) {
        list_not_saved(&format!("shortcuts: {e}"));
    }
}

/// As many groups, and apps in a group, as can be clicked.
const GROUP_MAX: usize = 32;

/// False: see `load_quick_links`.
fn load_pin_folders() -> bool {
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
        *ST_FOLDERS.borrow_mut() = out;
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
    let idx = ST_IDX.borrow();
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
    *ST_FOLDERS.borrow_mut() = seeded;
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

fn load_notes_cache() {
    let mut notes = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(notes_path()) {
        for line in raw.lines() {
            let t = line.trim();
            if !t.is_empty() {
                notes.push(t.to_string());
                if notes.len() >= 12 {
                    break;
                }
            }
        }
    }
    *ST_NOTES_CACHE.borrow_mut() = notes;
}

fn add_note_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(note) = crate::app_frame::prompt_text(owner, "New Quick Note", "Type your note:", "") else {
        return;
    };
    let note = note.trim().replace(['\r', '\n'], " ");
    if note.is_empty() {
        return;
    }
    if let Err(e) = aether_core::proc::note_append(std::path::Path::new(&notes_path()), &note) {
        list_not_saved(&format!("note: {e}"));
    }
    load_notes_cache();
}

fn create_folder_interactive() {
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
    if ST_FOLDERS.borrow().len() >= GROUP_MAX {
        return super::popups::message("There is room for 32 groups. Remove one first", 0xE7BA, false, 4000);
    }
    let mut folders = ST_FOLDERS.borrow().clone();
    folders.push(PinFolder { name, items });
    save_pin_folders(&folders);
    *ST_FOLDERS.borrow_mut() = folders;
}

fn rename_open_folder_interactive() {
    let fi = ST_OPEN_FOLDER.get();
    if fi < 0 {
        return;
    }
    let cur = ST_FOLDERS.borrow().get(fi as usize).map(|f| f.name.clone()).unwrap_or_default();
    let owner = PAN.get();
    panel_close();
    let Some(name) = crate::app_frame::prompt_text(owner, "Rename Folder", "New folder name:", &cur) else {
        return;
    };
    let name = name.trim().replace(['|', ';'], "");
    if name.is_empty() {
        return;
    }
    let mut folders = ST_FOLDERS.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        f.name = name;
        save_pin_folders(&folders);
        *ST_FOLDERS.borrow_mut() = folders;
    }
}

fn add_item_to_open_folder_interactive() {
    let fi = ST_OPEN_FOLDER.get();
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
    let mut folders = ST_FOLDERS.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        if f.items.len() >= GROUP_MAX {
            return super::popups::message("This group is full: 32 apps", 0xE7BA, false, 4000);
        }
        if !f.items.iter().any(|x| x.eq_ignore_ascii_case(&app_name)) {
            f.items.push(app_name);
            save_pin_folders(&folders);
            *ST_FOLDERS.borrow_mut() = folders;
        }
    }
}

fn remove_item_from_open_folder(item_idx: usize) {
    let fi = ST_OPEN_FOLDER.get();
    if fi < 0 {
        return;
    }
    let mut folders = ST_FOLDERS.borrow().clone();
    if let Some(f) = folders.get_mut(fi as usize) {
        if item_idx < f.items.len() {
            f.items.remove(item_idx);
            if f.items.is_empty() {
                folders.remove(fi as usize);
                ST_OPEN_FOLDER.set(-1);
            }
            save_pin_folders(&folders);
            *ST_FOLDERS.borrow_mut() = folders;
            if !PAN.get().0.is_null() {
                let _ = w12_invalidate(PAN.get(), None, false);
            }
        }
    }
}

/// Resolve a folder item name to either an APPS index (`Ok(ai)`) or a ST_IDX index (`Err(idx)`).
fn resolve_folder_item(name: &str) -> Option<Result<i32, i32>> {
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
    let idx = ST_IDX.borrow();
    if let Some(pos) = idx.iter().position(|e| e.name.to_ascii_lowercase() == low) {
        return Some(Err(pos as i32));
    }
    if let Some(pos) = idx.iter().position(|e| e.name.to_ascii_lowercase().contains(&low)) {
        return Some(Err(pos as i32));
    }
    None
}

fn open_folder_item(name: &str) {
    match resolve_folder_item(name) {
        Some(Ok(ai)) => start_pick(ai),
        Some(Err(ix)) => {
            let uri = {
                let list = ST_IDX.borrow();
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

fn draw_resolved_icon(name: &str, x: f32, y: f32, sz: f32, a: f32) {
    let p = PALETTE.borrow();
    match resolve_folder_item(name) {
        Some(Ok(ai)) => {
            let mut apps = APPS.borrow_mut();
            if let Some(app) = apps.get_mut(ai as usize) {
                if app.icon.src.is_some() {
                    draw_icon_at(&mut app.icon, x, y, sz, a);
                    return;
                }
            }
        }
        Some(Err(ix)) => {
            let hit = StHit {
                kind: ST_HIT_APP_INDEX,
                reference: ix,
                score: 0,
                match_pos: -1,
                match_len: 0,
                order: 0,
            };
            st_hit_icon_draw_sized(&hit, x, y, sz, a, s(sz.max(24.0)));
            return;
        }
        None => {}
    }
    glyph(0xE71D, TF_GLYPH.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.5, p.sub, a);
}

fn expand_env_str(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let src = to_wide_z(s);
    let mut buf = [0u16; 520];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&src), Some(&mut buf[..]))
    };
    if n == 0 {
        s.to_string()
    } else {
        let len = (n as usize).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }
}

fn open_quick_link(target: &str) {
    let exp = expand_env_str(target.trim());
    let dir = DIR.borrow().clone();
    let local_exe = format!("{dir}\\{exp}");
    if !exp.contains('\\') && !exp.contains('/') && !exp.contains(':') && std::path::Path::new(&local_exe).is_file() {
        pan_uri(&local_exe);
        return;
    }
    if std::path::Path::new(&exp).is_dir() {
        panel_close();
        crate::shell::open::open_folder_window(&exp);
        return;
    }
    pan_uri(&exp);
}

fn add_quick_link_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(label) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Display name (e.g. Projects, GitHub, Spotify):",
        "",
    ) else {
        return;
    };
    let label = label.trim().replace('|', "-");
    if label.is_empty() {
        return;
    }
    let Some(target) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Target path, executable, or URL (e.g. D:\\Projects, wt.exe, https://github.com):",
        "",
    ) else {
        return;
    };
    let target = target.trim().replace('|', "");
    if target.is_empty() {
        return;
    }
    if !load_quick_links() {
        return list_not_saved("shortcuts");
    }
    let mut items = ST_QL_ITEMS.borrow().clone();
    items.push(QuickLinkItem {
        glyph: guess_ql_glyph(&target),
        label,
        target,
    });
    save_quick_links(&items);
    *ST_QL_ITEMS.borrow_mut() = items;
}

fn remove_quick_link(idx: usize) {
    let mut items = ST_QL_ITEMS.borrow().clone();
    if idx < items.len() {
        items.remove(idx);
        save_quick_links(&items);
        *ST_QL_ITEMS.borrow_mut() = items;
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
    }
}

fn open_quick_links_editor() {
    let path = quick_links_path();
    if !std::path::Path::new(&path).is_file() {
        let items = ST_QL_ITEMS.borrow().clone();
        let defaults = default_quick_links();
        save_quick_links(if items.is_empty() { &defaults } else { &items });
    }
    panel_close();
    if !crate::apps::edit_text(&path) {
        crate::shell::open::shell_open(&path);
    }
}

fn side_hub_hidden_by_ini() -> bool {
    let raw = ini_string("start", "side_card", "shortcuts", 32);
    matches!(raw.trim().to_ascii_lowercase().as_str(), "none" | "off" | "hidden")
}

fn active_side_tab() -> i32 {
    let cur = ST_SIDE_TAB.get();
    if (0..=2).contains(&cur) {
        return cur;
    }
    let raw = ini_string("start", "side_card", "shortcuts", 32);
    let def = if raw.trim().eq_ignore_ascii_case("nectarlink")
        || raw.trim().eq_ignore_ascii_case("phone")
        || crate::nl_json::is_installed()
    {
        0
    } else {
        2
    };
    ST_SIDE_TAB.set(def);
    def
}

/// The panel uses this to measure PN_START (supports `start_size` presets and custom `startW`/`startH`, `71-20`).
pub fn start_measure(cw: &mut i32, ch: &mut i32) {
    let preset = ini_string("shell", "start_size", "default", 16);
    let (def_w, def_h) = if preset.eq_ignore_ascii_case("compact") {
        (680, 580)
    } else if preset.eq_ignore_ascii_case("wide") {
        (960, 740)
    } else {
        (START_W, START_H)
    };
    let w = ini_int("shell", "startW", def_w).clamp(560, 1120);
    let h = ini_int("shell", "startH", def_h).clamp(480, 900);
    *cw = s(w as f32);
    *ch = s(h as f32);
    if !ST_USER_OK.get() {
        let mut buf = ST_USER.borrow_mut();
        let mut n: u32 = buf.len() as u32;
        let ok = unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut n) }.is_ok();
        ST_USER_OK.set(ok);
    }
    st_all_apps_invalidate();
    start_lists_invalidate();
    load_quick_links();
    load_notes_cache();
    start_nl_check();
    if crate::nl_json::is_installed() {
        crate::features::nectarlink::open();
    }
    st_idx_refresh();
    load_pin_folders();
}

/// Clears the query, power menu, selection, open folder, and scroll state.
pub fn start_reset() {
    ST_QUERY.borrow_mut()[0] = 0;
    ST_Q_LEN.set(0);
    ST_POWER.set(0);
    ST_OPEN_FOLDER.set(-1);
    ST_SEL.set(0);
    ST_HOME_SEL.set(-1);
    ST_ALL_APPS_MODE.set(false);
    all_scroll_reset();
    ST_ALL_SELECTED.set(-1);
    super::start::start_icons_slim();
    super::filesearch::fs_icon_free_all();
}

/// A typed character. `start_key` handles Enter, Backspace and Esc.
pub fn start_char(ch: u16) {
    if ch < 32 || ch == 127 {
        return;
    }
    if ST_POWER.get() != 0 {
        ST_POWER.set(0);
        return;
    }
    if ST_OPEN_FOLDER.get() >= 0 {
        ST_OPEN_FOLDER.set(-1);
    }
    super::run_mode::run_mode_typed();
    st_query_edit(|q| crate::text_edit::typed("start", q, ch, START_MAXQ as usize));
}

/// The text in the search box.
pub fn st_query_text() -> String {
    let q = ST_QUERY.borrow();
    let n = (ST_Q_LEN.get().max(0) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

fn st_query_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let old = st_query_text();
    let mut t = old.clone();
    let used = edit(&mut t);
    if t != old {
        let units: Vec<u16> = t.encode_utf16().take(START_MAXQ as usize).collect();
        let mut q = ST_QUERY.borrow_mut();
        q.fill(0);
        q[..units.len()].copy_from_slice(&units);
        ST_Q_LEN.set(units.len() as i32);
        ST_SEL.set(0);
    }
    used
}

/// Keyboard focus on the home page: 0..pins is Pinned, then Recent. -1 = no focus.
pub static ST_HOME_SEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

pub const HOME_PIN_COLS: i32 = 6;
pub const HOME_REC_COLS: i32 = 2;
pub const HOME_REC_MAX: i32 = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HomeDir {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

pub fn home_nav(cur: i32, pins: i32, recs: i32, dir: HomeDir) -> i32 {
    let total = pins + recs;
    if total <= 0 {
        return -1;
    }
    match dir {
        HomeDir::First => return 0,
        HomeDir::Last => return total - 1,
        _ => {}
    }
    if cur < 0 || cur >= total {
        return 0;
    }
    if cur < pins {
        let row = cur / HOME_PIN_COLS;
        let col = cur % HOME_PIN_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_PIN_COLS - 1 && cur + 1 < pins { cur + 1 } else { cur },
            HomeDir::Up => if row > 0 { cur - HOME_PIN_COLS } else { cur },
            HomeDir::Down => {
                let below = cur + HOME_PIN_COLS;
                if below < pins {
                    below
                } else if (row + 1) * HOME_PIN_COLS < pins {
                    pins - 1
                } else if recs > 0 {
                    pins
                } else {
                    cur
                }
            }
            _ => cur,
        }
    } else {
        let k = cur - pins;
        let row = k / HOME_REC_COLS;
        let col = k % HOME_REC_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_REC_COLS - 1 && cur + 1 < total { cur + 1 } else { cur },
            HomeDir::Up => {
                if row > 0 {
                    cur - HOME_REC_COLS
                } else if pins > 0 {
                    let start = ((pins - 1) / HOME_PIN_COLS) * HOME_PIN_COLS;
                    (start + col).min(pins - 1)
                } else {
                    cur
                }
            }
            HomeDir::Down => if cur + HOME_REC_COLS < total { cur + HOME_REC_COLS } else { cur },
            _ => cur,
        }
    }
}

fn home_app_at(sel: i32) -> Option<i32> {
    let pins = ST_PIN.borrow();
    if sel < 0 {
        return None;
    }
    if (sel as usize) < pins.len() {
        return Some(pins[sel as usize]);
    }
    let recs = ST_REC.borrow();
    let k = sel as usize - pins.len();
    recs.iter().take(HOME_REC_MAX as usize).nth(k).copied()
}

fn home_focus_ring(x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F) {
    stroke_rr(x0 + sf(1.0), y0 + sf(1.0), x1 - sf(1.0), y1 - sf(1.0), sf(10.0), c, 0.9, sf(1.5));
}

#[cfg(test)]
mod home_nav_tests {
    use super::{home_nav, HomeDir};

    #[test]
    fn empty_home_has_no_focus() {
        assert_eq!(home_nav(-1, 0, 0, HomeDir::Down), -1);
    }

    #[test]
    fn first_arrow_focuses_first_item() {
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Down), 0);
        assert_eq!(home_nav(-1, 0, 3, HomeDir::Right), 0);
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Last), 10);
    }

    #[test]
    fn pinned_grid_moves_within_rows() {
        assert_eq!(home_nav(5, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Left), 6);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Left), 0);
        assert_eq!(home_nav(4, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Up), 1);
    }

    #[test]
    fn down_into_partial_last_row_lands_on_last_pin() {
        assert_eq!(home_nav(4, 8, 0, HomeDir::Down), 7);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn down_from_last_pin_row_goes_to_recent() {
        assert_eq!(home_nav(6, 8, 3, HomeDir::Down), 8);
        assert_eq!(home_nav(3, 6, 3, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn recent_list_two_columns_and_partial_row() {
        assert_eq!(home_nav(8, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Left), 8);
        assert_eq!(home_nav(8, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Right), 10);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Up), 7);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Up), 8);
    }

    #[test]
    fn recent_up_without_pins_stays() {
        assert_eq!(home_nav(0, 0, 3, HomeDir::Up), 0);
        assert_eq!(home_nav(2, 0, 3, HomeDir::Down), 2);
    }

    #[test]
    fn home_and_end_and_out_of_range() {
        assert_eq!(home_nav(7, 8, 3, HomeDir::First), 0);
        assert_eq!(home_nav(0, 8, 3, HomeDir::Last), 10);
        assert_eq!(home_nav(99, 8, 3, HomeDir::Down), 0);
    }
}

/// Fills Pinned, Recent and the search results.
fn start_build_lists() {
    let napps = crate::features::dock::parts::apps_count();
    if START_LAST_N.get() != napps {
        START_LAST_N.set(napps);
        start_lists_invalidate();
    }
    if ST_LISTS_READY.get() {
        st_search();
        return;
    }
    {
        let apps = APPS.borrow();
        let mut pin = vec![0i32; START_PINS.max(0) as usize];
        let n = w12_start_build_pin_indices(&apps[..], napps, START_PINS, &mut pin[..]);
        pin.truncate(n.max(0) as usize);
        let mut rec: Vec<i32> = Vec::new();
        let lim = (napps.max(0) as usize).min(apps.len());
        for pass in 0..2 {
            for i in 0..lim {
                if !apps[i].wins.is_empty() && apps[i].fg == (pass == 0) {
                    rec.push(i as i32);
                }
            }
        }
        *ST_PIN.borrow_mut() = pin;
        *ST_REC.borrow_mut() = rec;
    }
    ST_LISTS_READY.set(true);
    st_search();
}

/// Closes the panel, then starts program `ai`.
pub fn start_pick(ai: i32) {
    if ai < 0 || ai >= crate::features::dock::parts::apps_count() {
        return;
    }
    panel_close();
    crate::features::dock::clicks::click_app(ai, false);
}

/// Runs a command of the power menu.
pub fn start_power_do(what: i32) {
    panel_close();
    if what == 1 {
        type PfnSuspend = unsafe extern "system" fn(u8, u8, u8) -> u8;
        if let Ok(pp) = unsafe { LoadLibraryW(w!("powrprof.dll")) } {
            let proc = unsafe { GetProcAddress(pp, windows::core::PCSTR(b"SetSuspendState\0".as_ptr())) };
            if let Some(p) = proc {
                let f: PfnSuspend = unsafe { std::mem::transmute(p) };
                unsafe { f(0, 0, 0) };
            }
        }
        return;
    }
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_OTHER.0 | SHTDN_REASON_MINOR_OTHER.0 | SHTDN_REASON_FLAG_PLANNED.0,
    );
    if what == 4 {
        let _ = unsafe { ExitWindowsEx(EWX_LOGOFF, reason) };
        return;
    }
    let mut tok = HANDLE(std::ptr::null_mut());
    let access = TOKEN_ACCESS_MASK(TOKEN_ADJUST_PRIVILEGES.0 | TOKEN_QUERY.0);
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut tok) }.is_ok() {
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: LUID { LowPart: 0, HighPart: 0 },
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        if unsafe { LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid) }
            .is_ok()
        {
            let _ = unsafe {
                AdjustTokenPrivileges(tok, false, Some(&tp as *const TOKEN_PRIVILEGES), 0, None, None)
            };
        }
        let _ = unsafe { CloseHandle(tok) };
    }
    if what >= 5 && !crate::printers::has_active_print_jobs() && aether_core::pe_info::update_initiate_shutdown(what == 5) {
        return;
    }
    let flags = if what == 2 || what == 5 {
        EWX_REBOOT
    } else {
        EXIT_WINDOWS_FLAGS(EWX_SHUTDOWN.0 | EWX_POWEROFF.0)
    };
    let _ = unsafe { ExitWindowsEx(flags, reason) };
}

pub fn start_key(vk: i32) -> bool {
    let is = |k: VIRTUAL_KEY| vk == k.0 as i32;

    if is(VK_ESCAPE) && ST_POWER.get() != 0 {
        ST_POWER.set(0);
        return true;
    }
    if is(VK_ESCAPE) && ST_OPEN_FOLDER.get() >= 0 {
        ST_OPEN_FOLDER.set(-1);
        return true;
    }
    if ST_POWER.get() == 0 {
        let before = ST_Q_LEN.get();
        if st_query_edit(|q| crate::text_edit::key("start", q, vk as u16, START_MAXQ as usize)) {
            if ST_Q_LEN.get() > before {
                super::run_mode::run_mode_typed();
            }
            return true;
        }
    }
    if is(VK_ESCAPE) {
        if ST_Q_LEN.get() == 0 {
            if ST_ALL_SCROLL.get() > 0 {
                all_scroll_to(0);
                return true;
            }
            return false;
        }
        start_reset();
        return true;
    }
    if ST_POWER.get() == 0 && super::run_mode::run_mode_key(vk) {
        return true;
    }
    if ST_Q_LEN.get() == 0 && ST_POWER.get() == 0 {
        if is(VK_PRIOR) || is(VK_NEXT) {
            let page = (ST_UNIFIED_VIEW_H.get() * 0.85) as i32;
            let base = ST_ALL_TGT.get().round() as i32;
            all_scroll_to(base + if is(VK_NEXT) { page } else { -page });
            return true;
        }
        let dir = if is(VK_LEFT) {
            Some(HomeDir::Left)
        } else if is(VK_RIGHT) {
            Some(HomeDir::Right)
        } else if is(VK_UP) {
            Some(HomeDir::Up)
        } else if is(VK_DOWN) {
            Some(HomeDir::Down)
        } else if is(VK_HOME) {
            Some(HomeDir::First)
        } else if is(VK_END) {
            Some(HomeDir::Last)
        } else {
            None
        };
        if let Some(dir) = dir {
            let pins = ST_PIN.borrow().len() as i32;
            let recs = (ST_REC.borrow().len() as i32).min(HOME_REC_MAX);
            ST_HOME_SEL.set(home_nav(ST_HOME_SEL.get(), pins, recs, dir));
            return true;
        }
        if is(VK_RETURN) && ST_HOME_SEL.get() >= 0 {
            if let Some(ai) = home_app_at(ST_HOME_SEL.get()) {
                start_pick(ai);
            }
            return PANEL_OPEN.get() == PN_START;
        }
    }
    if ST_Q_LEN.get() == 0 || ST_POWER.get() != 0 {
        return false;
    }
    start_build_lists();
    if is(VK_DOWN) || is(VK_UP) {
        let n = ST_N_HITS.get() + 1;
        let delta = if is(VK_DOWN) { 1 } else { n - 1 };
        ST_SEL.set((ST_SEL.get() + delta) % n);
        return true;
    }
    if is(VK_RETURN) {
        st_open_hit(ST_SEL.get());
        return PANEL_OPEN.get() == PN_START;
    }
    false
}


include!("all_apps.rs");
include!("right_col.rs");
