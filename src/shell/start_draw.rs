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

/// Where `spin` and `pin` come from for `w12_start_build_pin_indices` (start_lists.rs).
impl AppLike for App {
    fn spin(&self) -> i32 {
        self.spin
    }
    fn pin(&self) -> i32 {
        self.pin
    }
}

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

fn load_quick_links() {
    let path = quick_links_path();
    let items = if let Ok(text) = std::fs::read_to_string(&path) {
        let mut parsed = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let mut parts = line.splitn(3, '|');
            let label = parts.next().unwrap_or("").trim();
            let target = parts.next().unwrap_or("").trim();
            if label.is_empty() || target.is_empty() {
                continue;
            }
            let glyph = parts
                .next()
                .and_then(|g| u16::from_str_radix(g.trim().trim_start_matches("0x"), 16).ok())
                .unwrap_or_else(|| guess_ql_glyph(target));
            parsed.push(QuickLinkItem {
                label: label.to_string(),
                target: target.to_string(),
                glyph,
            });
            if parsed.len() >= 12 {
                break;
            }
        }
        parsed
    } else {
        default_quick_links()
    };
    *ST_QL_ITEMS.borrow_mut() = items;
}

fn save_quick_links(items: &[QuickLinkItem]) {
    let mut out = String::from(
        "# AetherRS Start Quick Access shortcuts (one per line: Label|Target|GlyphHex)\r\n\
         # Targets can be folder paths, %USERPROFILE%\\..., executables, or https:// URLs.\r\n",
    );
    for it in items {
        out.push_str(&format!("{}|{}|{:04X}\r\n", it.label, it.target, it.glyph));
    }
    let _ = std::fs::write(quick_links_path(), out);
}

fn load_pin_folders() {
    let path = pin_folders_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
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
                    .take(16)
                    .collect();
                out.push(PinFolder { name: name.to_string(), items });
                if out.len() >= 16 {
                    break;
                }
            }
        }
        *ST_FOLDERS.borrow_mut() = out;
        return;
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
}

fn save_pin_folders(folders: &[PinFolder]) {
    let mut out = String::from("# AetherRS Start Pin Folders (Name|App1;App2;App3)\r\n");
    for f in folders {
        out.push_str(&format!("{}|{}\r\n", f.name, f.items.join(";")));
    }
    let _ = std::fs::write(pin_folders_path(), out);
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
    let path = notes_path();
    let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    existing.push_str(&note);
    existing.push('\n');
    let _ = std::fs::write(&path, existing);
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
        .take(16)
        .collect();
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
        open_folder_window(&exp);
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
    let mut items = ST_QL_ITEMS.borrow().clone();
    if items.is_empty() && !std::path::Path::new(&quick_links_path()).is_file() {
        items = default_quick_links();
    }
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
        shell_open(&path);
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
        nl_api_open();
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
    let napps = apps_count();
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
    if ai < 0 || ai >= apps_count() {
        return;
    }
    panel_close();
    click_app(ai, false);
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
    if what >= 5 && crate::updates::pending::shut_down(what == 5) {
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

// ---------------------------------------------------------------------------
// Smooth unified scrolling (refresh-rate-aware exponential smoothing)
// ---------------------------------------------------------------------------
static ST_ALL_SCROLL_F: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_TGT: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
static ST_ALL_ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub fn all_apps_anim_active() -> bool {
    ST_ALL_ANIM_ON.get()
}

fn unified_max_scroll() -> f32 {
    (ST_UNIFIED_TOTAL_H.get() - ST_UNIFIED_VIEW_H.get()).max(0.0)
}

fn all_anim_set(on: bool) {
    let was = ST_ALL_ANIM_ON.get();
    if on && !was {
        ST_ALL_ANIM_ON.set(true);
        ST_ALL_CLOCK.start();
        aether_core::anim::boost_begin();
        aether_core::anim::beat(MSG.get(), T_ALLSCROLL as usize);
    } else if !on && was {
        ST_ALL_ANIM_ON.set(false);
        aether_core::anim::beat_end(MSG.get(), T_ALLSCROLL as usize);
        aether_core::anim::boost_end();
    }
}

pub fn all_scroll_to(t: i32) {
    let max_s = unified_max_scroll();
    let tf = (t as f32).clamp(0.0, max_s);
    ST_ALL_TGT.set(tf);
    if !aether_core::anim::is_enabled() {
        ST_ALL_SCROLL_F.set(tf);
        ST_ALL_SCROLL.set(tf.round() as i32);
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
        return;
    }
    if (tf - ST_ALL_SCROLL_F.get()).abs() > 0.25 {
        let was_active = ST_ALL_ANIM_ON.get();
        all_anim_set(true);
        if !was_active {
            all_apps_tick();
        }
    }
}

pub fn all_scroll_reset() {
    all_anim_set(false);
    ST_ALL_SCROLL.set(0);
    ST_ALL_SCROLL_F.set(0.0);
    ST_ALL_TGT.set(0.0);
}

pub fn all_apps_tick() {
    let open = PANEL_OPEN.get() == PN_START && ST_Q_LEN.get() == 0 && !PAN.get().0.is_null();
    if !open {
        all_anim_set(false);
        return;
    }
    let dt_s = (ST_ALL_CLOCK.step() / 1000.0).clamp(0.001, 0.05);
    let cur = ST_ALL_SCROLL_F.get();
    let tgt = ST_ALL_TGT.get().clamp(0.0, unified_max_scroll());
    let diff = tgt - cur;
    let next = if diff.abs() <= 0.35 || !aether_core::anim::is_enabled() {
        tgt
    } else {
        aether_core::anim::exp_smooth(cur, tgt, 16.0, dt_s)
    };
    ST_ALL_SCROLL_F.set(next);
    ST_ALL_SCROLL.set(next.round() as i32);
    if (next - tgt).abs() <= 0.35 {
        ST_ALL_SCROLL_F.set(tgt);
        ST_ALL_SCROLL.set(tgt.round() as i32);
        all_anim_set(false);
    }
    let _ = w12_invalidate(PAN.get(), None, false);
}

pub fn start_wheel(delta: i32) {
    if ST_Q_LEN.get() != 0 || ST_OPEN_FOLDER.get() >= 0 {
        return;
    }
    let step = s(42.0);
    let moved = unsafe { MulDiv(delta, step * 5 / 2, WHEEL_DELTA as i32) };
    let base = if (ST_ALL_TGT.get() - ST_ALL_SCROLL_F.get()).abs() > 0.5 {
        ST_ALL_TGT.get().round() as i32
    } else {
        ST_ALL_SCROLL.get()
    };
    all_scroll_to(base - moved);
}

// ---------------------------------------------------------------------------
// Category & Filter Classification for All Apps
// ---------------------------------------------------------------------------

fn app_matches_filter(rf: StAllAppRef, filter: i32) -> bool {
    if filter == 0 {
        return true;
    }
    st_all_app_with_name(rf, |name| {
        let low = name.to_ascii_lowercase();
        let is_aether = low.contains("aether") || low.starts_with("aether");
        let is_tool = low.contains("manager")
            || low.contains("monitor")
            || low.contains("editor")
            || low.contains("terminal")
            || low.contains("powershell")
            || low.contains("command prompt")
            || low.contains("control panel")
            || low.contains("settings")
            || low.contains("cleanup")
            || low.contains("services")
            || low.contains("scheduler")
            || low.contains("diagnostic")
            || low.contains("firewall")
            || low.contains("registry")
            || low.contains("properties")
            || low.contains("configuration")
            || low.contains("disk")
            || low.contains("volume")
            || low.contains("calculator")
            || low.contains("clock")
            || low.contains("snipping")
            || low.contains("notepad");
        match filter {
            1 => is_aether,
            3 => is_tool,
            2 => !is_aether && !is_tool,
            _ => true,
        }
    })
}

fn app_category_name(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.contains("aether") {
        "AetherRS Apps"
    } else if low.contains("code")
        || low.contains("studio")
        || low.contains("git")
        || low.contains("terminal")
        || low.contains("powershell")
        || low.contains("command prompt")
        || low.contains("python")
        || low.contains("node")
        || low.contains("docker")
        || low.contains("wsl")
    {
        "Development"
    } else if low.contains("chrome")
        || low.contains("edge")
        || low.contains("firefox")
        || low.contains("brave")
        || low.contains("zen")
        || low.contains("opera")
        || low.contains("discord")
        || low.contains("telegram")
        || low.contains("whatsapp")
        || low.contains("slack")
        || low.contains("teams")
        || low.contains("mail")
    {
        "Internet & Communication"
    } else if low.contains("photo")
        || low.contains("media")
        || low.contains("spotify")
        || low.contains("vlc")
        || low.contains("paint")
        || low.contains("camera")
        || low.contains("blender")
        || low.contains("obs")
        || low.contains("music")
        || low.contains("video")
        || low.contains("recorder")
    {
        "Media & Graphics"
    } else if low.contains("manager")
        || low.contains("monitor")
        || low.contains("control panel")
        || low.contains("settings")
        || low.contains("cleanup")
        || low.contains("registry")
        || low.contains("services")
        || low.contains("scheduler")
        || low.contains("firewall")
        || low.contains("diagnostic")
        || low.contains("system")
        || low.contains("security")
    {
        "System & Admin Tools"
    } else {
        "Apps & Utilities"
    }
}

fn filtered_all_indices() -> Vec<i32> {
    let filter = ST_FILTER_MODE.get();
    let all = ST_ALL_APPS.borrow();
    let mut out = Vec::with_capacity(all.len());
    for (i, &rf) in all.iter().enumerate() {
        if app_matches_filter(rf, filter) {
            out.push(i as i32);
        }
    }
    out
}

fn is_all_row_pinned(all_idx: i32) -> bool {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return false;
    };
    let ident = ident_from_parsing(&parsing);
    let (in_start, _) = ident_pin_state(&ident);
    in_start
}

fn toggle_pin_all_row(all_idx: i32) {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return;
    };
    let ident = ident_from_parsing(&parsing);
    start_pin_toggle_ident(&ident);
    start_lists_invalidate();
    if !PAN.get().0.is_null() {
        let _ = w12_invalidate(PAN.get(), None, false);
    }
}

// ---------------------------------------------------------------------------
// Click Activation
// ---------------------------------------------------------------------------

pub fn start_activate(id: i32) {
    if ST_POWER.get() != 0 {
        if id == PAN_ID_START_SLEEP {
            start_power_do(1);
        } else if id == PAN_ID_START_RESTART {
            ST_POWER.set(2);
        } else if id == PAN_ID_START_OFF {
            ST_POWER.set(3);
        } else if id == PAN_ID_START_UPD_RESTART {
            ST_POWER.set(5);
        } else if id == PAN_ID_START_UPD_OFF {
            ST_POWER.set(6);
        } else if id == PAN_ID_START_WINDOWS {
            ST_POWER.set(0);
            panel_close();
            crate::to_windows::ask();
        } else if id == PAN_ID_START_YES {
            start_power_do(ST_POWER.get());
        } else if id != PAN_ID_START_PMENU {
            ST_POWER.set(0);
        }
        return;
    }

    // Inline Folder Popup modal intercepts clicks when open.
    if ST_OPEN_FOLDER.get() >= 0 {
        if id == PAN_ID_START_FOLDER_CLOSE || id == PAN_ID_START_DISMISS {
            ST_OPEN_FOLDER.set(-1);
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
            let fi = ST_OPEN_FOLDER.get() as usize;
            let ii = (id - PAN_ID_START_FITEM) as usize;
            let name = ST_FOLDERS.borrow().get(fi).and_then(|f| f.items.get(ii)).cloned();
            ST_OPEN_FOLDER.set(-1);
            if let Some(n) = name {
                open_folder_item(&n);
            }
            return;
        }
        if id != PAN_ID_START_FOLDER_BACK {
            ST_OPEN_FOLDER.set(-1);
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
        open_folder_window(&expand_env_str("%USERPROFILE%"));
        return;
    }
    if id == PAN_ID_START_FOOT_DOCS {
        panel_close();
        open_folder_window(&expand_env_str("%USERPROFILE%\\Documents"));
        return;
    }
    if id == PAN_ID_START_FOOT_DL {
        panel_close();
        open_folder_window(&expand_env_str("%USERPROFILE%\\Downloads"));
        return;
    }
    if id == PAN_ID_START_FOOT_PIC {
        panel_close();
        open_folder_window(&expand_env_str("%USERPROFILE%\\Pictures"));
        return;
    }
    if id == PAN_ID_START_SIDE_COLLAPSE {
        ST_SIDE_COLLAPSED.set(!ST_SIDE_COLLAPSED.get());
        return;
    }
    if (PAN_ID_START_SIDE_TAB..PAN_ID_START_SIDE_TAB + 3).contains(&id) {
        ST_SIDE_TAB.set(id - PAN_ID_START_SIDE_TAB);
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
        ST_PIN_EXPANDED.set(!ST_PIN_EXPANDED.get());
        return;
    }
    if id == PAN_ID_START_ALL_VIEW {
        all_scroll_to(ST_UNIFIED_ALL_Y.get().round() as i32);
        return;
    }
    if id == PAN_ID_START_HOME {
        all_scroll_to(0);
        return;
    }
    if (PAN_ID_START_VIEW_MODE..PAN_ID_START_VIEW_MODE + 3).contains(&id) {
        ST_VIEW_MODE.set(id - PAN_ID_START_VIEW_MODE);
        return;
    }
    if (PAN_ID_START_FILTER..PAN_ID_START_FILTER + 4).contains(&id) {
        ST_FILTER_MODE.set(id - PAN_ID_START_FILTER);
        return;
    }
    if (PAN_ID_START_FOLDER..PAN_ID_START_FOLDER + 32).contains(&id) {
        ST_OPEN_FOLDER.set(id - PAN_ID_START_FOLDER);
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
            let _ = std::fs::write(&path, "");
        }
        if !crate::apps::edit_text(&path) {
            shell_open(&path);
        }
        return;
    }
    if (PAN_ID_START_ALPHA..PAN_ID_START_ALPHA + 26).contains(&id) {
        let letter = id - PAN_ID_START_ALPHA;
        let target = char::from(b'A' + letter as u8);
        let filtered = filtered_all_indices();
        let meta = ST_ALL_META.borrow();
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
        let dst = ST_UNIFIED_ALL_Y.get() + pos as f32 * row_step;
        all_scroll_to(dst.round() as i32);
        return;
    }
    if id >= PAN_ID_START_ALL_MENU && id - PAN_ID_START_ALL_MENU < st_all_len() {
        let idx = id - PAN_ID_START_ALL_MENU;
        let _ = super::start::start_context_menu_for_all_idx(PAN.get(), idx);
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
        ST_UPDATE_READY.set(crate::updates::pending::ready());
        ST_POWER.set(1);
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
        let target = ST_QL_ITEMS.borrow().get(idx).map(|it| it.target.clone());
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
        let exe = ST_NL_EXE.borrow().clone();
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
        st_open_hit(ST_N_HITS.get());
    } else if id == PAN_ID_START_OPEN {
        st_open_hit(ST_SEL.get());
    } else if id >= PAN_ID_START_RES && id < PAN_ID_START_RES + START_HITS {
        st_open_hit(id - PAN_ID_START_RES);
    }
}

// ---------------------------------------------------------------------------
// Text & Icon Helpers
// ---------------------------------------------------------------------------

fn pt2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn c_bytes(buf: &[u8]) -> &[u8] {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    &buf[..end]
}

fn st_layout(text_s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, center: bool, clip: bool) {
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let wide = to_wide(&crate::lang::tr(text_s));
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else { return };
    unsafe {
        let _ = lay.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = lay.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let align = if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        let _ = lay.SetTextAlignment(align);
    }
    set_color(c, 1.0);
    let opts = if clip { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, opts) };
    }
}

fn st_text_wrap(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, false, true);
}

fn st_text_wrap_c(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, true, true);
}

/// Borderless pinned app tile at rest; subtle frosted hover fill only on pointer hover (Part D).
fn start_pin_cell(ai: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let dragging_this = ST_PIN_DRAG_ON.get() && ST_PIN_DRAG_AI.get() == ai;
    let drop_target = ST_PIN_DRAG_ON.get() && ST_PIN_DRAG_OVER.get() == ai;
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(12.0), PAN_ID_START_PIN + ai);
    if drop_target {
        fill_rr(x0, y0, x1, y1, sf(12.0), p.accent_soft, 1.0);
        fill_rr(x0 + sf(1.0), y0 + sf(8.0), x0 + sf(4.5), y1 - sf(8.0), sf(2.0), p.accent, 1.0);
    } else if dragging_this {
        stroke_rr(x0 + sf(1.0), y0 + sf(1.0), x1 - sf(1.0), y1 - sf(1.0), sf(12.0), p.accent, 0.45, sf(1.2));
    }
    let icon_sz = sf(34.0);
    let t = y0 + sf(10.0);
    let cx = (x0 + x1) * 0.5;
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, t, icon_sz, if dragging_this { 0.35 } else { 1.0 });
    if !app.wins.is_empty() {
        fill_rr(cx - sf(3.0), t + icon_sz + sf(3.0), cx + sf(3.0), t + icon_sz + sf(6.0), sf(1.5), p.accent, 1.0);
    }
    text(
        &app.name,
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        t + icon_sz + sf(8.0),
        x1 - sf(3.0),
        y1 - sf(4.0),
        p.text,
        if dragging_this { 0.4 } else { 1.0 },
    );
}

/// Custom 2x2 Pin Folder tile with mini frosted 2x2 icon preview container.
fn start_folder_cell(fi: usize, folder: &PinFolder, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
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

/// A recommended program row with icon, name and status.
fn start_row(ai: i32, id: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(10.0), id);
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, x0 + sf(10.0), y0 + (y1 - y0 - sf(28.0)) * 0.5, sf(28.0), 1.0);
    let nw = app.wins.len() as i32;
    let sub = if nw > 1 {
        format!("{nw} windows")
    } else if nw == 1 {
        "Running".to_string()
    } else if app.pin >= 0 || app.spin != 0 {
        "Pinned".to_string()
    } else {
        "Recently used".to_string()
    };
    text(&app.name, TF_S.borrow().as_ref(), x0 + sf(46.0), y0 + sf(7.0), x1 - sf(8.0), y0 + sf(25.0), p.text, 1.0);
    text(&sub, TF_SUB.borrow().as_ref(), x0 + sf(46.0), y0 + sf(25.0), x1 - sf(8.0), y1 - sf(5.0), p.sub, 1.0);
}

// ---------------------------------------------------------------------------
// Sticky Collapsible Right Column: Phone (NectarLink Hub) | Notes | Files
// ---------------------------------------------------------------------------

struct PhoneInfo {
    has_android: bool,
    online: bool,
    name: Option<String>,
    link: String,
    has_battery: bool,
    battery: i32,
    charging: bool,
}

fn nl_phone_info() -> PhoneInfo {
    let g = NL_DEVICES.borrow();
    match g.as_ref() {
        Some(d) => PhoneInfo {
            has_android: d.has_android,
            online: d.primary.online,
            name: std::str::from_utf8(c_bytes(&d.primary.name)).ok().map(|x| x.to_string()),
            link: String::from_utf8_lossy(c_bytes(&d.primary.link)).into_owned(),
            has_battery: d.primary.has_battery,
            battery: d.primary.battery_level,
            charging: d.primary.charging,
        },
        None => PhoneInfo {
            has_android: false,
            online: false,
            name: None,
            link: String::new(),
            has_battery: false,
            battery: 0,
            charging: false,
        },
    }
}

fn start_right_hub(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    let inn = sf(14.0);
    let tab = active_side_tab();

    // Outer frosted hub surface with subtle border
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));

    // Top Header: Icon + Title + Collapse button
    let hdr_y = t + sf(12.0);
    let (hdr_glyph, hdr_title) = match tab {
        0 => (0xE8EAu16, "NectarLink Hub"),
        1 => (0xE70Bu16, "Quick Notes"),
        _ => (0xE734u16, "Quick Access"),
    };
    if tab == 0 {
        let mut ic = ST_NL_ICON.borrow_mut();
        if ic.src.is_some() {
            draw_icon_at(&mut ic, l + inn, hdr_y + sf(2.0), sf(18.0), 1.0);
        } else {
            glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
        }
    } else {
        glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
    }
    text(hdr_title, TF_B.borrow().as_ref(), l + inn + sf(24.0), hdr_y, r - inn - sf(28.0), hdr_y + sf(22.0), p.text, 1.0);

    // Collapse button top-right
    let col_x0 = r - inn - sf(24.0);
    let col_y0 = hdr_y - sf(1.0);
    pan_hover(col_x0, col_y0, r - inn, col_y0 + sf(24.0), sf(7.0), PAN_ID_START_SIDE_COLLAPSE);
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), col_x0 + sf(12.0), col_y0 + sf(12.0), sf(7.0), p.sub, 1.0);

    // 3 Segmented Pill Tabs: Phone | Notes | Files
    let tabs_y0 = hdr_y + sf(30.0);
    let tabs_h = sf(30.0);
    let tabs_x0 = l + inn;
    let tabs_x1 = r - inn;
    fill_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.panel, 0.55);
    stroke_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.sep, 0.8, sf(1.0));
    let tab_w = (tabs_x1 - tabs_x0 - sf(6.0)) / 3.0;
    for (ti, lbl) in ["Phone", "Notes", "Files"].iter().enumerate() {
        let tx0 = tabs_x0 + sf(3.0) + ti as f32 * tab_w;
        let tx1 = tx0 + tab_w;
        let ty0 = tabs_y0 + sf(3.0);
        let ty1 = tabs_y0 + tabs_h - sf(3.0);
        let active = tab == ti as i32;
        if active {
            fill_rr(tx0, ty0, tx1, ty1, sf(8.0), p.chip_hover, 1.0);
            stroke_rr(tx0, ty0, tx1, ty1, sf(8.0), p.accent, 0.55, sf(1.0));
        }
        pan_hover(tx0, ty0, tx1, ty1, sf(8.0), PAN_ID_START_SIDE_TAB + ti as i32);
        text(lbl, TF_XSC.borrow().as_ref(), tx0, ty0, tx1, ty1, if active { p.text } else { p.sub }, 1.0);
    }

    let body_t = tabs_y0 + tabs_h + sf(12.0);
    match tab {
        0 => start_hub_phone_body(l, body_t, r, b, inn),
        1 => start_hub_notes_body(l, body_t, r, b, inn),
        _ => start_hub_files_body(l, body_t, r, b, inn),
    }
}

fn start_hub_phone_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let nd = nl_phone_info();
    let nl = ST_NL.get();
    let has_phone = NL_API_STATE.get() == NL_API_READY && nd.has_android;
    let phone_online = has_phone && nd.online;

    // Device Status Card
    let card_h = sf(84.0);
    let cx0 = l + inn;
    let cx1 = r - inn;
    fill_rr(cx0, t, cx1, t + card_h, sf(12.0), p.panel, 0.65);
    stroke_rr(cx0, t, cx1, t + card_h, sf(12.0), p.sep, 0.9, sf(1.0));

    // Phone silhouette graphic left
    let ph_x0 = cx0 + sf(12.0);
    let ph_y0 = t + sf(12.0);
    let ph_w = sf(34.0);
    let ph_h = sf(60.0);
    fill_rr(ph_x0, ph_y0, ph_x0 + ph_w, ph_y0 + ph_h, sf(8.0), p.chip_hover, 1.0);
    stroke_rr(ph_x0, ph_y0, ph_x0 + ph_w, ph_y0 + ph_h, sf(8.0), if phone_online { p.accent } else { p.sep }, 0.85, sf(1.5));
    fill_rr(ph_x0 + sf(11.0), ph_y0 + sf(5.0), ph_x0 + ph_w - sf(11.0), ph_y0 + sf(8.0), sf(1.5), p.sub2, 0.8);
    let face = if phone_online { 0xE8EA } else if nl == 0 { 0xE896 } else { 0xEA6A };
    glyph(face, TF_GLYPH.borrow().as_ref(), ph_x0 + ph_w * 0.5, ph_y0 + ph_h * 0.54, sf(9.0), if phone_online { p.accent } else { p.sub }, 1.0);

    let tx0 = ph_x0 + ph_w + sf(12.0);
    let dev_title = if has_phone {
        nd.name.clone().unwrap_or_else(|| "Android Phone".to_string())
    } else if nl == 2 {
        "NectarLink".to_string()
    } else if nl == 1 {
        "NectarLink idle".to_string()
    } else {
        "Phone Link".to_string()
    };
    text(crate::lang::keep(&dev_title), TF_B.borrow().as_ref(), tx0, t + sf(12.0), cx1 - sf(10.0), t + sf(32.0), p.text, 1.0);

    // Status pill with semantic green dot when connected
    let st_y = t + sf(36.0);
    let green = rgba(52, 211, 153, 1.0);
    let green_bg = rgba(52, 211, 153, 0.16);
    let (pill_bg, dot_col, st_txt) = if phone_online {
        let bat = if nd.has_battery {
            format!("Connected \u{00B7} {}%{}", nd.battery, if nd.charging { " \u{26A1}" } else { "" })
        } else {
            "Connected".to_string()
        };
        (green_bg, green, bat)
    } else if has_phone {
        (p.chip_hover, p.sub2, "Offline".to_string())
    } else if nl == 2 {
        (p.accent_soft, p.accent, "Ready to pair".to_string())
    } else if nl == 1 {
        (p.chip_hover, p.sub2, "Not running".to_string())
    } else {
        (p.chip_hover, p.sub2, "Not installed".to_string())
    };
    fill_rr(tx0, st_y, cx1 - sf(10.0), st_y + sf(22.0), sf(11.0), pill_bg, 1.0);
    fill_rr(tx0 + sf(8.0), st_y + sf(8.0), tx0 + sf(14.0), st_y + sf(14.0), sf(3.0), dot_col, 1.0);
    text(&st_txt, TF_XS.borrow().as_ref(), tx0 + sf(19.0), st_y, cx1 - sf(14.0), st_y + sf(22.0), if phone_online { green } else { p.sub }, 1.0);

    let route_txt = if phone_online {
        match nd.link.as_str() {
            "lan" => "Local Wi-Fi",
            "tailscale" => "Tailscale",
            "relay" => "Internet relay",
            _ => "Linked via NectarLink",
        }
    } else if nl == 0 {
        "Install NectarLink to sync"
    } else {
        "Open NectarLink to connect"
    };
    text(route_txt, TF_XS.borrow().as_ref(), tx0, t + sf(61.0), cx1 - sf(10.0), t + sf(77.0), p.sub2, 1.0);

    // Bottom buttons reserved space
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    // 2x2 Frosted Quick-Action Cards (matching contoh start menu.jpeg)
    let grid_t = t + card_h + sf(12.0);
    let gap = sf(8.0);
    let cw = (cx1 - cx0 - gap) * 0.5;
    let ch = ((b1t - sf(14.0) - grid_t - gap) * 0.5).clamp(sf(66.0), sf(92.0));
    let cards: [(u16, &str); 4] = [
        (0xEA8F, "Phone\nnotifications"),
        (0xE8B7, "Send & receive\nfiles"),
        (0xE77F, "Shared\nclipboard"),
        (0xE7F4, "Screen\nmirroring"),
    ];
    for (k, (g, lbl)) in cards.iter().enumerate() {
        let col = (k % 2) as f32;
        let row = (k / 2) as f32;
        let x0 = cx0 + col * (cw + gap);
        let y0 = grid_t + row * (ch + gap);
        let x1 = x0 + cw;
        let y1 = y0 + ch;
        if y1 > b1t - sf(6.0) {
            break;
        }
        fill_rr(x0, y0, x1, y1, sf(12.0), p.panel, 0.55);
        stroke_rr(x0, y0, x1, y1, sf(12.0), p.sep, 0.85, sf(1.0));
        pan_hover(x0, y0, x1, y1, sf(12.0), PAN_ID_START_NL);
        fill_rr(x0 + sf(10.0), y0 + sf(10.0), x0 + sf(34.0), y0 + sf(34.0), sf(8.0), p.accent_soft, 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), x0 + sf(22.0), y0 + sf(22.0), sf(9.0), p.accent, 1.0);
        st_text_wrap(lbl, &TF_XS, x0 + sf(10.0), y0 + sf(40.0), x1 - sf(8.0), y1 - sf(6.0), p.text);
    }

    // Accent-outlined Open NectarLink pill button
    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_NL);
    text(
        if nl != 0 { "Open NectarLink" } else { "Connect Phone" },
        TF_SSC.borrow().as_ref(),
        cx0,
        b1t,
        cx1,
        b1b,
        p.text,
        1.0,
    );

    // Mobile device settings link
    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_PHONE);
    text("Mobile device settings", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

fn start_hub_notes_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let notes = ST_NOTES_CACHE.borrow().clone();
    let mut y = t;
    if notes.is_empty() {
        fill_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.panel, 0.5);
        stroke_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.sep, 0.8, sf(1.0));
        st_text_wrap(
            "No quick notes yet.\nClick \"+ New Note\" below to jot down a reminder synced with Notch Notes.",
            &TF_S,
            cx0 + sf(12.0),
            y + sf(14.0),
            cx1 - sf(12.0),
            y + sf(82.0),
            p.sub,
        );
    } else {
        for note in notes.iter().take(8) {
            let nh = sf(44.0);
            if y + nh > b1t - sf(8.0) {
                break;
            }
            fill_rr(cx0, y, cx1, y + nh, sf(10.0), p.panel, 0.55);
            stroke_rr(cx0, y, cx1, y + nh, sf(10.0), p.sep, 0.8, sf(1.0));
            fill_rr(cx0 + sf(3.0), y + sf(10.0), cx0 + sf(6.0), y + nh - sf(10.0), sf(1.5), p.accent, 0.85);
            pan_hover(cx0, y, cx1, y + nh, sf(10.0), PAN_ID_START_NOTE_OPEN);
            text(crate::lang::keep(note), TF_S.borrow().as_ref(), cx0 + sf(14.0), y + sf(4.0), cx1 - sf(10.0), y + nh - sf(4.0), p.text, 1.0);
            y += nh + sf(6.0);
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_NOTE_NEW);
    text("+ New Note", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_NOTE_OPEN);
    text("Open in Notepad", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

fn start_hub_files_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let items = ST_QL_ITEMS.borrow().clone();
    let mut y = t;
    let row_h = sf(38.0);
    let row_gap = sf(4.0);
    if items.is_empty() {
        st_text_wrap(
            "No shortcuts yet. Click \"+ Add shortcut\" below to add folders, apps, or URLs.",
            &TF_S,
            cx0,
            y + sf(8.0),
            cx1,
            b1t - sf(10.0),
            p.sub,
        );
    } else {
        for (i, it) in items.iter().take(12).enumerate() {
            if y + row_h > b1t - sf(8.0) {
                break;
            }
            let open_id = PAN_ID_START_QL_OPEN + i as i32;
            let del_id = PAN_ID_START_QL_DEL + i as i32;
            let del_x0 = cx1 - sf(26.0);
            let hovered = PAN_HOV.get() == open_id || PAN_HOV.get() == del_id;
            pan_hover(cx0 - sf(2.0), y, del_x0 - sf(2.0), y + row_h, sf(10.0), open_id);
            fill_rr(cx0 + sf(2.0), y + sf(6.0), cx0 + sf(28.0), y + sf(32.0), sf(8.0), p.accent_soft, 1.0);
            glyph(it.glyph, TF_GLYPH.borrow().as_ref(), cx0 + sf(15.0), y + sf(19.0), sf(9.0), p.accent, 1.0);
            text(&it.label, TF_S.borrow().as_ref(), cx0 + sf(36.0), y, del_x0 - sf(4.0), y + row_h, p.text, 1.0);
            pan_hover(del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), sf(8.0), del_id);
            if hovered {
                text("\u{00D7}", TF_SC.borrow().as_ref(), del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), p.sub, 1.0);
            }
            y += row_h + row_gap;
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_QL_ADD);
    text("+ Add shortcut", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_QL_EDIT);
    text("Edit shortcuts file", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

// ---------------------------------------------------------------------------
// Bottom Footer Bar: User Profile + 4 Bordered Quick-Folder Pills + Settings/Lock/Power
// ---------------------------------------------------------------------------

fn start_footer(w: f32, m: f32, foot_t: f32) {
    let p = PALETTE.borrow();
    let fy = foot_t + sf(29.0);
    fill_rr(m, foot_t, w - m, foot_t + sf(1.0), 0.0, p.sep, 1.0);

    // Left: User circular avatar + bold name + subtitle
    let user_w = sf(190.0);
    pan_hover(m - sf(6.0), fy - sf(22.0), m + user_w, fy + sf(22.0), sf(10.0), PAN_ID_START_USER);
    fill_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent_soft, 1.0);
    stroke_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent, 0.5, sf(1.0));
    let user_ok = ST_USER_OK.get();
    let user_buf: [u16; 128] = *ST_USER.borrow();
    let ini: String = if user_ok && user_buf[0] != 0 {
        let mut c0 = user_buf[0];
        if (b'a' as u16..=b'z' as u16).contains(&c0) {
            c0 -= 32;
        }
        String::from_utf16_lossy(&[c0])
    } else {
        "?".to_string()
    };
    text(&ini, TF_SSC.borrow().as_ref(), m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), p.accent, 1.0);
    let name = if user_ok { from_wide(&user_buf) } else { "Account".to_string() };
    text(&name, TF_B.borrow().as_ref(), m + sf(44.0), fy - sf(17.0), m + user_w, fy + sf(1.0), p.text, 1.0);
    text("Local account", TF_XS.borrow().as_ref(), m + sf(44.0), fy + sf(1.0), m + user_w, fy + sf(17.0), p.sub, 1.0);

    // Right: Settings, Lock, Power icon buttons
    let btn_sz = sf(34.0);
    let btn_gap = sf(4.0);
    let pwr_x1 = w - m;
    let pwr_x0 = pwr_x1 - btn_sz;
    let lock_x1 = pwr_x0 - btn_gap;
    let lock_x0 = lock_x1 - btn_sz;
    let gear_x1 = lock_x0 - btn_gap;
    let gear_x0 = gear_x1 - btn_sz;
    let by0 = fy - btn_sz * 0.5;
    let by1 = fy + btn_sz * 0.5;

    if ST_POWER.get() != 0 {
        fill_rr(pwr_x0, by0, pwr_x1, by1, sf(9.0), p.active, 1.0);
    }
    pan_hover(pwr_x0, by0, pwr_x1, by1, sf(9.0), PAN_ID_START_POWER);
    glyph(0xE7E8, TF_GLYPH_MD.borrow().as_ref(), (pwr_x0 + pwr_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(lock_x0, by0, lock_x1, by1, sf(9.0), PAN_ID_START_LOCK);
    glyph(0xE72E, TF_GLYPH_MD.borrow().as_ref(), (lock_x0 + lock_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(gear_x0, by0, gear_x1, by1, sf(9.0), PAN_ID_START_GEAR);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), (gear_x0 + gear_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    // Vertical separator before Quick-Folder Pills
    let sep_x = gear_x0 - sf(10.0);
    fill_rr(sep_x, fy - sf(11.0), sep_x + sf(1.0), fy + sf(11.0), 0.0, p.sep, 1.0);

    // 4 Crisp Bordered Quick-Folder Pills (Explorer, Docs, Downloads, Pictures) when width allows
    let pills: [(i32, u16, &str, f32); 4] = [
        (PAN_ID_START_FOOT_PIC, 0xEB9F, "Pictures", 80.0),
        (PAN_ID_START_FOOT_DL, 0xE896, "Downloads", 92.0),
        (PAN_ID_START_FOOT_DOCS, 0xE8B7, "Docs", 66.0),
        (PAN_ID_START_FOOT_EXP, 0xEC50, "Explorer", 82.0),
    ];
    let mut rx = sep_x - sf(10.0);
    let ph = sf(28.0);
    let py0 = fy - ph * 0.5;
    let py1 = fy + ph * 0.5;
    for (pid, gl, lbl, pw_dip) in pills {
        let pw = sf(pw_dip);
        let px0 = rx - pw;
        if px0 < m + user_w + sf(8.0) {
            break;
        }
        fill_rr(px0, py0, rx, py1, sf(9.0), p.chip, 0.9);
        stroke_rr(px0, py0, rx, py1, sf(9.0), p.sep, 0.95, sf(1.0));
        pan_hover(px0, py0, rx, py1, sf(9.0), pid);
        glyph(gl, TF_GLYPH_SM.borrow().as_ref(), px0 + sf(14.0), fy, sf(7.5), p.sub, 1.0);
        text(lbl, TF_XS.borrow().as_ref(), px0 + sf(25.0), py0, rx - sf(6.0), py1, p.text, 1.0);
        rx = px0 - sf(6.0);
    }
}

// ---------------------------------------------------------------------------
// Power Menu Popup
// ---------------------------------------------------------------------------

static ST_UPDATE_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub fn power_entries(update: bool) -> Vec<(i32, u16, &'static str)> {
    let mut v = vec![(PAN_ID_START_SLEEP, 0xE708, "Sleep")];
    if update {
        v.push((PAN_ID_START_UPD_RESTART, 0xE777, "Update and restart"));
        v.push((PAN_ID_START_UPD_OFF, 0xE7E8, "Update and shut down"));
    }
    v.push((PAN_ID_START_RESTART, 0xE72C, "Restart"));
    v.push((PAN_ID_START_OFF, 0xE7E8, "Shut down"));
    v
}

fn start_power_menu(w: f32, h: f32, m: f32, foot_t: f32) {
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);
    let p = PALETTE.borrow();
    let power = ST_POWER.get();
    let ask = power >= 2;
    let rs = power == 2 || power == 5;
    let upd = power >= 5;
    let mut rows = power_entries(ST_UPDATE_READY.get());
    if crate::to_windows::possible() {
        rows.push((PAN_ID_START_WINDOWS, 0xE7F4, "Switch to Windows"));
    }
    let r = w - m;
    let l = r - sf(220.0);
    let b = foot_t - sf(6.0);
    let t = b - if ask { sf(112.0) } else { sf(14.0) + rows.len() as f32 * sf(42.0) };
    for i in 0..4 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(3.0), r + e, b + e + sf(3.0), sf(14.0) + e, p.shadow, 0.08);
    }
    surface(l, t, r, b, sf(14.0), p.panel);
    stroke_rr(l, t, r, b, sf(14.0), p.sep, 1.0, sf(1.0));
    pan_hit(l, t, r, b, PAN_ID_START_PMENU);
    if !ask {
        for (i, &(id, gl, lb)) in rows.iter().enumerate() {
            let y0 = t + sf(8.0) + i as f32 * sf(42.0);
            let y1 = y0 + sf(40.0);
            pan_hover(l + sf(6.0), y0, r - sf(6.0), y1, sf(10.0), id);
            glyph(gl, TF_GLYPH_MD.borrow().as_ref(), l + sf(28.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
            text(lb, TF_B.borrow().as_ref(), l + sf(48.0), y0, r - sf(12.0), y1, p.text, 1.0);
        }
        return;
    }
    let title = match (upd, rs) {
        (true, true) => "Update and restart?",
        (true, false) => "Update and shut down?",
        (false, true) => "Restart now?",
        (false, false) => "Shut down now?",
    };
    text(title, TF_B.borrow().as_ref(), l + sf(16.0), t + sf(12.0), r - sf(16.0), t + sf(36.0), p.text, 1.0);
    text("Save your work first.", TF_SUB.borrow().as_ref(), l + sf(16.0), t + sf(36.0), r - sf(16.0), t + sf(56.0), p.sub, 1.0);
    let by0 = b - sf(48.0);
    let by1 = b - sf(12.0);
    let mid = (l + r) * 0.5;
    fill_rr(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), p.chip, 1.0);
    pan_hover(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), PAN_ID_START_NO);
    text("Cancel", TF_SSC.borrow().as_ref(), l + sf(12.0), by0, mid - sf(4.0), by1, p.text, 1.0);
    fill_rr(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), p.chip_hover, 1.0);
    pan_hover(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), PAN_ID_START_YES);
    let aksi = if rs { "Restart" } else { "Shut down" };
    text(aksi, TF_SSC.borrow().as_ref(), mid + sf(4.0), by0, r - sf(12.0), by1, p.text, 1.0);
}

// ---------------------------------------------------------------------------
// Floating Inline Pin Folder Popup (matching contoh start menu.jpeg)
// ---------------------------------------------------------------------------

fn start_folder_popup_draw(w: f32, h: f32, m: f32, lx1: f32) {
    let fi = ST_OPEN_FOLDER.get();
    if fi < 0 {
        return;
    }
    let Some(folder) = ST_FOLDERS.borrow().get(fi as usize).cloned() else {
        ST_OPEN_FOLDER.set(-1);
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

// ---------------------------------------------------------------------------
// Search Results View (kept crisp and responsive)
// ---------------------------------------------------------------------------

fn st_text_hl(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mpos: i32, mlen: i32) {
    let wide = to_wide(s);
    let n = wide.len() as i32;
    if mpos < 0 || mlen <= 0 || mpos >= n {
        text(s, f, l, t, r, b, c, 1.0);
        return;
    }
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else {
        text(s, Some(f), l, t, r, b, c, 1.0);
        return;
    };
    let rg = DWRITE_TEXT_RANGE { startPosition: mpos as u32, length: mlen as u32 };
    unsafe {
        let _ = lay.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, rg);
    }
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }
}

fn st_hit_icon_draw(hh: &StHit, x: f32, y: f32, sz: f32) {
    st_hit_icon_draw_sized(hh, x, y, sz, 1.0, s(56.0));
}

fn st_hit_icon_draw_sized(hh: &StHit, x: f32, y: f32, sz: f32, a: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if hh.kind == ST_HIT_CALC || hh.kind == ST_HIT_CMD {
        let g: u16 = if hh.kind == ST_HIT_CALC { 0xE8EF } else { 0xE756 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.56, p.glyph, a);
        return;
    }
    let not_loaded = ST_IDX
        .borrow()
        .get(hh.reference as usize)
        .is_some_and(|ix| !ix.icon_tried);
    if hh.kind == ST_HIT_APP_INDEX && not_loaded {
        super::start::start_icon_want(hh.reference, decode_px);
        fill_rr(x, y, x + sz, y + sz, sz * 0.25, p.chip, a);
        return;
    }
    let drawn = st_hit_icon_with(hh, decode_px, |ic| {
        if ic.src.is_some() {
            draw_icon_at(ic, x, y, sz, a);
            true
        } else {
            false
        }
    });
    if !drawn {
        let g = if hh.kind == ST_HIT_SETTING { 0xE713 } else { 0xE71D };
        let col = if hh.kind == ST_HIT_SETTING { p.glyph } else { p.sub };
        let scale = if hh.kind == ST_HIT_SETTING { 0.56 } else { 0.5 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * scale, col, a);
    }
}

fn st_append_parent(dst: &mut String, path: &str) {
    let Some(end) = path.rfind('\\') else { return };
    let start = path[..end].rfind('\\').map_or(0, |i| i + 1);
    if end <= start {
        return;
    }
    let seg: Vec<u16> = path[start..end].encode_utf16().take(259).collect();
    dst.push_str(" \u{00B7} ");
    dst.push_str(&String::from_utf16_lossy(&seg));
}

fn st_web_indexing() -> bool {
    let q = from_wide(&ST_QUERY.borrow()[..]);
    let mut rest: &str = "";
    let mode = w12_query_classify(&q, Some(&mut rest));
    if (mode != W12Q_NORMAL && mode != W12Q_FILES) || rest.is_empty() || !fs_indexing() {
        return false;
    }
    let n = ST_N_HITS.get().max(0) as usize;
    let hits = ST_HITS.borrow();
    !hits.iter().take(n).any(|h| h.kind == ST_HIT_FILE)
}

fn st_hit_kind(hh: &StHit) -> String {
    if hh.kind == ST_HIT_SETTING {
        return if st_setting_is_app(hh.reference.max(0) as usize) {
            "App".to_string()
        } else {
            "Windows Settings".to_string()
        };
    }
    if hh.kind == ST_HIT_CALC {
        return "Calculator \u{00B7} Enter to copy".to_string();
    }
    if hh.kind == ST_HIT_CMD {
        return "Command \u{00B7} Ctrl+Shift+Enter as admin".to_string();
    }
    if hh.kind == ST_HIT_FILE {
        if let Some(fs) = st_fs_result() {
            if hh.reference >= 0 && hh.reference < fs.n {
                let idx = hh.reference as usize;
                let f = fs.flags[idx];
                let mut out = String::from(if f & crate::files::model::W12FX_DIR != 0 {
                    "Folder"
                } else if f & crate::files::model::W12FX_RECENT != 0 {
                    "Recent"
                } else {
                    "File"
                });
                let p = &fs.path[idx];
                let end = p.iter().position(|&c| c == 0).unwrap_or(p.len());
                let path = String::from_utf16_lossy(&p[..end]);
                st_append_parent(&mut out, &path);
                return out;
            }
        }
    }
    if hh.kind == ST_HIT_APP_LIST {
        let apps = APPS.borrow();
        if let Some(a) = apps.get(hh.reference as usize) {
            if !a.wins.is_empty() {
                return "App \u{2022} Running".to_string();
            }
            if a.pin >= 0 || a.spin != 0 {
                return "App \u{2022} Pinned".to_string();
            }
        }
    }
    "App".to_string()
}

fn st_res_row(k: i32, x0: f32, y0: f32, x1: f32, y1: f32, big: bool) {
    let p = PALETTE.borrow();
    let sel = k == ST_SEL.get();
    if sel {
        fill_rr(x0, y0, x1, y1, sf(10.0), p.chip_hover, 1.0);
        let cy = (y0 + y1) * 0.5;
        let half = sf(if big { 10.0 } else { 8.0 });
        fill_rr(x0, cy - half, x0 + sf(3.0), cy + half, sf(1.5), p.accent, 1.0);
    }
    let n_hits = ST_N_HITS.get();
    let id = if k == n_hits { PAN_ID_START_FILES } else { PAN_ID_START_RES + k };
    pan_hover(x0, y0, x1, y1, sf(10.0), id);
    if k == n_hits {
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        let full_label = format!("Search the web: \u{201C}{}\u{201D}", rest);
        let wide: Vec<u16> = full_label.encode_utf16().take(START_MAXQ as usize + 39).collect();
        let label = String::from_utf16_lossy(&wide);
        glyph(0xE774, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(26.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
        if st_web_indexing() {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0 + sf(3.0), x1 - sf(30.0), y0 + sf(21.0), p.text, 1.0);
            text("Indexing files\u{2026}", TF_SUB.borrow().as_ref(), x0 + sf(48.0), y0 + sf(21.0), x1 - sf(30.0), y1 - sf(1.0), p.sub, 1.0);
        } else {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, 1.0);
        }
        glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), x1 - sf(18.0), (y0 + y1) * 0.5, sf(8.0), p.sub, 1.0);
        return;
    }
    let hh: StHit = {
        let hits = ST_HITS.borrow();
        match hits.get(k as usize) {
            Some(h) => *h,
            None => return,
        }
    };
    if big {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(36.0)) * 0.5, sf(36.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_B.borrow().as_ref(), x0 + sf(62.0), y0 + sf(12.0), x1 - sf(12.0), y0 + sf(34.0), p.text, hh.match_pos, hh.match_len);
        let ket = st_hit_kind(&hh);
        text(&ket, TF_SUB.borrow().as_ref(), x0 + sf(62.0), y0 + sf(34.0), x1 - sf(12.0), y0 + sf(52.0), p.sub, 1.0);
    } else {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(24.0)) * 0.5, sf(24.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, hh.match_pos, hh.match_len);
    }
}

fn st_query_quoted_label(rest: &str) -> String {
    let quoted = format!("\u{201C}{}\u{201D}", rest);
    let wide: Vec<u16> = quoted.encode_utf16().take(START_MAXQ as usize + 39).collect();
    String::from_utf16_lossy(&wide)
}

fn st_preview(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));
    let cx = (l + r) * 0.5;
    let inn = sf(18.0);
    let sel = ST_SEL.get();
    let files = sel >= ST_N_HITS.get();
    let hit: Option<StHit> = if files { None } else { ST_HITS.borrow().get(sel as usize).copied() };
    let mut y = t + sf(36.0);
    if files {
        glyph(0xE774, TF_GLYPH_LG.borrow().as_ref(), cx, y + sf(28.0), sf(28.0), p.glyph, 1.0);
    } else if let Some(hh) = hit.as_ref() {
        st_hit_icon_draw(hh, cx - sf(28.0), y, sf(56.0));
    }
    y += sf(72.0);
    let title = if files {
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        st_query_quoted_label(rest)
    } else {
        hit.as_ref().map(st_hit_name).unwrap_or_default()
    };
    st_text_wrap_c(&title, &TF_MEDC, l + inn, y, r - inn, y + sf(44.0), p.text);
    y += sf(46.0);
    let ket = if files {
        "Open in browser".to_string()
    } else {
        hit.as_ref().map(st_hit_kind).unwrap_or_default()
    };
    text(&ket, TF_SC.borrow().as_ref(), l + inn, y, r - inn, y + sf(18.0), p.sub, 1.0);
    y += sf(34.0);
    fill_rr(l + inn, y, r - inn, y + 1.0, 0.0, p.sep, 1.0);
    y += sf(14.0);
    let bh = sf(40.0);
    fill_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent_soft, 1.0);
    stroke_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent, 0.85, sf(1.4));
    pan_hover(l + inn, y, r - inn, y + bh, sf(20.0), PAN_ID_START_OPEN);
    let icon: u16 = if files { 0xE721 } else { 0xE8A7 };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), l + inn + sf(22.0), y + bh * 0.5, sf(8.0), p.accent, 1.0);
    let aksi = if files { "Search" } else { "Open" };
    text(aksi, TF_SSC.borrow().as_ref(), l + inn, y, r - inn, y + bh, p.text, 1.0);
    text("\u{2191} \u{2193} select  \u{2022}  Enter open", TF_XSC.borrow().as_ref(), l + inn, b - sf(34.0), r - inn, b - sf(14.0), p.sub2, 1.0);
}

fn start_query_draw(m: f32, top: f32, lx1: f32) {
    let p = PALETTE.borrow();
    let q_len = ST_Q_LEN.get();
    let h = sf(42.0);
    if q_len == 0 {
        text(
            "Search apps, files, settings, or =math...",
            TF_B.borrow().as_ref(),
            m + sf(42.0),
            top,
            lx1 - sf(16.0),
            top + h,
            p.sub,
            1.0,
        );
        return;
    }
    let x = m + sf(42.0);
    let right = lx1 - sf(38.0);
    let q = st_query_text();
    let (caret, sel) = crate::text_edit::view("start", &q);
    let x_of = |at: usize| (x + super::core_c1::measure_text(&q[..at], TF_B.borrow().as_ref())).min(right);
    if !sel.is_empty() {
        fill_rr(x_of(sel.start) - sf(1.0), top + sf(9.0), x_of(sel.end) + sf(1.0), top + sf(33.0), sf(4.0), p.accent, 0.45);
    }
    text(&q, TF_B.borrow().as_ref(), x, top, right, top + h, p.text, 1.0);
    if sel.is_empty() {
        let cx = x_of(caret) + sf(1.0);
        fill_rr(cx, top + sf(12.0), cx + sf(1.5), top + sf(30.0), 0.0, p.accent, 1.0);
    }
    // Clear button
    let clr_x0 = lx1 - sf(34.0);
    pan_hover(clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), sf(14.0), PAN_ID_START_Q_CLEAR);
    text("\u{00D7}", TF_SC.borrow().as_ref(), clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), p.sub, 1.0);
}

// ---------------------------------------------------------------------------
// Unified Scrollable Left Column (Pinned + Pin Folders -> Recommended -> All)
// ---------------------------------------------------------------------------

fn draw_all_app_icon(rf: StAllAppRef, x: f32, y: f32, sz: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if rf.kind == 0 {
        let hit = StHit {
            kind: ST_HIT_APP_INDEX,
            reference: rf.reference,
            score: 0,
            match_pos: -1,
            match_len: 0,
            order: 0,
        };
        st_hit_icon_draw_sized(&hit, x, y, sz, 1.0, decode_px);
    } else {
        let drawn = {
            let mut apps = APPS.borrow_mut();
            match apps.get_mut(rf.reference as usize) {
                Some(app) if app.icon.src.is_some() => {
                    draw_icon_at(&mut app.icon, x, y, sz, 1.0);
                    true
                }
                _ => false,
            }
        };
        if !drawn {
            glyph(0xE71D, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.5, p.sub, 1.0);
        }
    }
}

fn draw_all_list_row(
    orig_i: i32,
    rf: StAllAppRef,
    group_label: Option<&'static str>,
    m: f32,
    list_right: f32,
    y: f32,
    row_h: f32,
    clip_t: f32,
    clip_b: f32,
    decode_px: i32,
) {
    if y + row_h <= clip_t || y >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let x0 = if group_label.is_some() || ST_VIEW_MODE.get() == 2 { m + sf(30.0) } else { m };
    let x1 = list_right;
    if let Some(gl) = group_label {
        fill_rr(m, y + sf(7.0), m + sf(24.0), y + sf(31.0), sf(8.0), p.accent_soft, 1.0);
        text(gl, TF_SSC.borrow().as_ref(), m, y + sf(7.0), m + sf(24.0), y + sf(31.0), p.accent, 1.0);
    }
    let row_id = PAN_ID_START_ALL_APP + orig_i;
    let pin_id = PAN_ID_START_ALL_PIN + orig_i;
    let menu_id = PAN_ID_START_ALL_MENU + orig_i;
    let hov = PAN_HOV.get();
    let row_hovered = hov == row_id || hov == pin_id || hov == menu_id;

    let menu_w = sf(28.0);
    let pin_w = sf(50.0);
    let text_right = if row_hovered { x1 - menu_w - pin_w - sf(10.0) } else { x1 - sf(10.0) };

    if row_hovered {
        fill_rr(x0, y, x1, y + row_h, sf(9.0), p.hover, 1.0);
    }
    pan_hit(x0, y.max(clip_t), if row_hovered { text_right } else { x1 }, (y + row_h).min(clip_b), row_id);

    draw_all_app_icon(rf, x0 + sf(8.0), y + (row_h - sf(22.0)) * 0.5, sf(22.0), decode_px);
    st_all_app_with_name(rf, |name| {
        text(crate::lang::keep(name), TF_S.borrow().as_ref(), x0 + sf(38.0), y, text_right, y + row_h, p.text, 1.0);
    });

    // Inline hover quick actions: Pin star pill + '...' context menu button
    if row_hovered {
        let pinned = is_all_row_pinned(orig_i);
        let px1 = x1 - menu_w - sf(6.0);
        let px0 = px1 - pin_w;
        let py0 = y + sf(6.0);
        let py1 = y + row_h - sf(6.0);
        fill_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent_soft } else { p.chip }, 1.0);
        stroke_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent } else { p.sep }, 0.85, sf(1.0));
        pan_hover(px0, py0.max(clip_t), px1, py1.min(clip_b), sf(8.0), pin_id);
        text(if pinned { "Pinned" } else { "Pin" }, TF_XSC.borrow().as_ref(), px0, py0, px1, py1, if pinned { p.accent } else { p.text }, 1.0);

        let mx0 = x1 - menu_w - sf(2.0);
        let mx1 = x1 - sf(2.0);
        fill_rr(mx0, py0, mx1, py1, sf(8.0), p.chip, 1.0);
        pan_hover(mx0, py0.max(clip_t), mx1, py1.min(clip_b), sf(8.0), menu_id);
        glyph(0xE712, TF_GLYPH_SM.borrow().as_ref(), (mx0 + mx1) * 0.5, (py0 + py1) * 0.5, sf(7.5), p.sub, 1.0);
    }
}

fn start_unified_left_draw(m: f32, lx1: f32, list_top: f32, list_bottom: f32) {
    st_all_apps_ensure();
    let p = PALETTE.borrow();
    let view_h = (list_bottom - list_top).max(sf(120.0));
    ST_UNIFIED_VIEW_H.set(view_h);
    let scroll_f = ST_ALL_SCROLL_F.get().clamp(0.0, unified_max_scroll());
    let view_mode = ST_VIEW_MODE.get();
    let filter_mode = ST_FILTER_MODE.get();
    let show_az_rail = view_mode == 2;
    let rail_w = if show_az_rail { sf(20.0) } else { sf(8.0) };
    let content_r = lx1 - rail_w - sf(4.0);
    let col_w = content_r - m;

    let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: (m - sf(2.0)).floor(),
        top: list_top.floor(),
        right: (content_r + sf(2.0)).ceil(),
        bottom: list_bottom.ceil(),
    };
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe {
            rt.PushAxisAlignedClip(&clip, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED)
        };
    }

    let mut cy: f32 = 0.0; // content-space cursor

    // ------------------------------------------------------------------ 1. PINNED
    let hdr_h = sf(28.0);
    let py = list_top + cy - scroll_f;
    let pins: Vec<i32> = ST_PIN.borrow().clone();
    let folders: Vec<PinFolder> = ST_FOLDERS.borrow().clone();
    let total_pinned_tiles = folders.len() + pins.len();

    if py + hdr_h > list_top && py < list_bottom {
        text("Pinned", TF_B.borrow().as_ref(), m, py, m + sf(80.0), py + hdr_h, p.text, 1.0);
        if total_pinned_tiles > 0 {
            let cx0 = m + sf(64.0);
            fill_rr(cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), sf(9.0), p.chip, 1.0);
            text(&total_pinned_tiles.to_string(), TF_XSC.borrow().as_ref(), cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), p.sub, 1.0);
        }
        // Right buttons: "+ Folder" & "Show all >" / "Show less"
        let show_lbl = if ST_PIN_EXPANDED.get() { "Show less" } else { "Show all \u{203A}" };
        let show_w = sf(78.0);
        let add_w = sf(74.0);
        let sx0 = content_r - show_w;
        let ax0 = sx0 - sf(6.0) - add_w;
        fill_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.chip, 0.9);
        stroke_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.sep, 0.9, sf(1.0));
        pan_hover(ax0, (py + sf(2.0)).max(list_top), sx0 - sf(6.0), (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_ADD);
        text("+ Folder", TF_XSC.borrow().as_ref(), ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), p.text, 1.0);

        fill_rr(sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), sf(11.0), p.chip_hover, 0.9);
        pan_hover(sx0, (py + sf(2.0)).max(list_top), content_r, (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_EXPAND);
        text(show_lbl, TF_XSC.borrow().as_ref(), sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), p.text, 1.0);
    }
    cy += hdr_h + sf(6.0);

    let pin_cols: usize = if col_w >= sf(500.0) { 6 } else { 5 };
    let pin_gap = sf(6.0);
    let cell_w = (col_w - (pin_cols as f32 - 1.0) * pin_gap) / pin_cols as f32;
    let cell_h = sf(76.0);
    let max_tiles = if ST_PIN_EXPANDED.get() { total_pinned_tiles } else { total_pinned_tiles.min(pin_cols * 2) };
    if total_pinned_tiles == 0 {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("No pinned apps yet — hover any app in All below to Pin.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(30.0);
    } else {
        for slot in 0..max_tiles {
            let col = slot % pin_cols;
            let row = slot / pin_cols;
            let x0 = m + col as f32 * (cell_w + pin_gap);
            let y0 = list_top + cy + row as f32 * (cell_h + pin_gap) - scroll_f;
            if slot < folders.len() {
                start_folder_cell(slot, &folders[slot], x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
            } else {
                let pi = slot - folders.len();
                let ai = pins[pi];
                start_pin_cell(ai, x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
                if ST_HOME_SEL.get() == pi as i32 && y0 + cell_h > list_top && y0 < list_bottom {
                    home_focus_ring(x0, y0, x0 + cell_w, y0 + cell_h, p.accent);
                }
            }
        }
        let pin_rows = (max_tiles + pin_cols - 1) / pin_cols;
        cy += pin_rows as f32 * (cell_h + pin_gap) + sf(8.0);
    }
    // Floating translucent ghost tile while dragging a Pinned app to reorder.
    if ST_PIN_DRAG_ON.get() {
        let drag_ai = ST_PIN_DRAG_AI.get();
        let cur = ST_PIN_DRAG_CUR.get();
        let pm = sf(PAN_MARGIN as f32);
        let gx = cur.x as f32 - pm - cell_w * 0.5;
        let gy = cur.y as f32 - pm - cell_h * 0.5;
        let gr = rf(gx, gy, gx + cell_w, gy + cell_h);
        fill_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.chip_hover, 0.92);
        stroke_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.accent, 0.95, sf(1.6));
        let mut apps = APPS.borrow_mut();
        if let Some(app) = apps.get_mut(drag_ai as usize) {
            let icon_sz = sf(34.0);
            let cx = (gr.left + gr.right) * 0.5;
            draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, gr.top + sf(10.0), icon_sz, 1.0);
            text(&app.name, TF_XSC.borrow().as_ref(), gr.left + sf(3.0), gr.top + sf(52.0), gr.right - sf(3.0), gr.bottom - sf(4.0), p.text, 1.0);
        }
    }

    // ------------------------------------------------------------------ 2. RECOMMENDED
    let sep1_y = list_top + cy - scroll_f;
    if sep1_y > list_top && sep1_y < list_bottom {
        fill_rr(m, sep1_y, content_r, sep1_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);
    let rec_hdr_y = list_top + cy - scroll_f;
    if rec_hdr_y + sf(24.0) > list_top && rec_hdr_y < list_bottom {
        text("Recommended", TF_B.borrow().as_ref(), m, rec_hdr_y, content_r, rec_hdr_y + sf(24.0), p.text, 1.0);
    }
    cy += sf(28.0);

    let recs: Vec<i32> = ST_REC.borrow().clone();
    if recs.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("Recent and running apps will appear here.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(32.0);
    } else {
        let rec_show = recs.len().min(HOME_REC_MAX as usize);
        let rw = (col_w - sf(8.0)) * 0.5;
        let rh = sf(48.0);
        let rgap = sf(4.0);
        for (i, &ai) in recs.iter().take(rec_show).enumerate() {
            let x0 = m + (i % 2) as f32 * (rw + sf(8.0));
            let y0 = list_top + cy + (i / 2) as f32 * (rh + rgap) - scroll_f;
            start_row(ai, PAN_ID_START_REC + ai, x0, y0, x0 + rw, y0 + rh, list_top, list_bottom);
            if ST_HOME_SEL.get() == (pins.len() + i) as i32 && y0 + rh > list_top && y0 < list_bottom {
                home_focus_ring(x0, y0, x0 + rw, y0 + rh, p.accent);
            }
        }
        let rec_rows = (rec_show + 1) / 2;
        cy += rec_rows as f32 * (rh + rgap) + sf(10.0);
    }

    // ------------------------------------------------------------------ 3. ALL APPS (UNIFIED)
    let sep2_y = list_top + cy - scroll_f;
    if sep2_y > list_top && sep2_y < list_bottom {
        fill_rr(m, sep2_y, content_r, sep2_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);

    let filtered = filtered_all_indices();
    let all_hdr_y = list_top + cy - scroll_f;
    if all_hdr_y + sf(30.0) > list_top && all_hdr_y < list_bottom {
        text("All", TF_B.borrow().as_ref(), m, all_hdr_y, m + sf(40.0), all_hdr_y + sf(28.0), p.text, 1.0);
        let cx0 = m + sf(32.0);
        fill_rr(cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), sf(9.0), p.chip, 1.0);
        text(&filtered.len().to_string(), TF_XSC.borrow().as_ref(), cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), p.sub, 1.0);

        // Segmented pill switcher: Category | Grid | List A-Z
        let seg_w = sf(204.0);
        let seg_x0 = content_r - seg_w;
        let seg_y0 = all_hdr_y + sf(1.0);
        let seg_y1 = all_hdr_y + sf(27.0);
        fill_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.chip, 0.9);
        stroke_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.sep, 0.85, sf(1.0));
        let sw = (seg_w - sf(6.0)) / 3.0;
        for (mi, lbl) in ["Category", "Grid", "List A-Z"].iter().enumerate() {
            let bx0 = seg_x0 + sf(3.0) + mi as f32 * sw;
            let bx1 = bx0 + sw;
            let active = view_mode == mi as i32;
            if active {
                fill_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.chip_hover, 1.0);
                stroke_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.accent, 0.55, sf(1.0));
            }
            pan_hover(bx0, (seg_y0 + sf(2.0)).max(list_top), bx1, (seg_y1 - sf(2.0)).min(list_bottom), sf(8.0), PAN_ID_START_VIEW_MODE + mi as i32);
            text(lbl, TF_XSC.borrow().as_ref(), bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), if active { p.text } else { p.sub }, 1.0);
        }
    }
    cy += sf(34.0);

    // Filter chips: All | AetherRS | Apps | Tools
    let chip_y = list_top + cy - scroll_f;
    if chip_y + sf(26.0) > list_top && chip_y < list_bottom {
        let mut fx = m;
        for (fi, (lbl, w_dip)) in [("All", 46.0), ("AetherRS", 76.0), ("Apps", 56.0), ("Tools", 58.0)].iter().enumerate() {
            let fw = sf(*w_dip);
            let active = filter_mode == fi as i32;
            if active {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.accent, 0.92);
            } else {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.chip, 0.85);
                stroke_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.sep, 0.85, sf(1.0));
            }
            pan_hover(fx, chip_y.max(list_top), fx + fw, (chip_y + sf(24.0)).min(list_bottom), sf(12.0), PAN_ID_START_FILTER + fi as i32);
            text(
                lbl,
                TF_XSC.borrow().as_ref(),
                fx,
                chip_y,
                fx + fw,
                chip_y + sf(24.0),
                if active { super::widgets::on_accent(p.accent) } else { p.sub },
                1.0,
            );
            fx += fw + sf(6.0);
        }
    }
    cy += sf(32.0);
    ST_UNIFIED_ALL_Y.set(cy);

    let decode_px = s(28.0);
    let all_refs = ST_ALL_APPS.borrow();
    let all_meta = ST_ALL_META.borrow();

    if filtered.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No apps match this filter." };
            text(note, TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(36.0);
    } else if view_mode == 1 {
        // GRID VIEW
        let gcols: usize = if col_w >= sf(500.0) { 5 } else { 4 };
        let ggap = sf(6.0);
        let gw = (col_w - (gcols as f32 - 1.0) * ggap) / gcols as f32;
        let gh = sf(74.0);
        let row_step = gh + ggap;
        let total_rows = (filtered.len() + gcols - 1) / gcols;
        let first_row = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(total_rows);
        let last_row = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(total_rows);
        for r_idx in first_row..last_row {
            for c_idx in 0..gcols {
                let idx_f = r_idx * gcols + c_idx;
                let Some(&orig_i) = filtered.get(idx_f) else { break };
                let Some(&rf) = all_refs.get(orig_i as usize) else { continue };
                let x0 = m + c_idx as f32 * (gw + ggap);
                let y0 = list_top + cy + r_idx as f32 * row_step - scroll_f;
                let x1 = x0 + gw;
                let y1 = y0 + gh;
                if y1 <= list_top || y0 >= list_bottom {
                    continue;
                }
                pan_hover(x0, y0.max(list_top), x1, y1.min(list_bottom), sf(11.0), PAN_ID_START_ALL_APP + orig_i);
                draw_all_app_icon(rf, (x0 + x1) * 0.5 - sf(16.0), y0 + sf(10.0), sf(32.0), s(36.0));
                st_all_app_with_name(rf, |name| {
                    text(crate::lang::keep(name), TF_XSC.borrow().as_ref(), x0 + sf(3.0), y0 + sf(48.0), x1 - sf(3.0), y1 - sf(4.0), p.text, 1.0);
                });
            }
        }
        cy += total_rows as f32 * row_step + sf(12.0);
    } else if view_mode == 0 {
        // CATEGORY VIEW
        let cats: [&str; 6] = [
            "AetherRS Apps",
            "System & Admin Tools",
            "Development",
            "Internet & Communication",
            "Media & Graphics",
            "Apps & Utilities",
        ];
        let mut buckets: [Vec<i32>; 6] = Default::default();
        for &orig_i in &filtered {
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                let cname = st_all_app_with_name(rf, app_category_name);
                let bi = cats.iter().position(|&c| c == cname).unwrap_or(5);
                buckets[bi].push(orig_i);
            }
        }
        let row_h = sf(36.0);
        let row_step = sf(38.0);
        for (bi, list) in buckets.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let hy = list_top + cy - scroll_f;
            if hy + sf(24.0) > list_top && hy < list_bottom {
                text(cats[bi], TF_SS.borrow().as_ref(), m, hy, content_r, hy + sf(22.0), p.accent, 1.0);
            }
            cy += sf(24.0);
            for &orig_i in list {
                let y = list_top + cy - scroll_f;
                if y + row_h > list_top && y < list_bottom {
                    if let Some(&rf) = all_refs.get(orig_i as usize) {
                        draw_all_list_row(orig_i, rf, None, m, content_r, y, row_h, list_top, list_bottom, decode_px);
                    }
                }
                cy += row_step;
            }
            cy += sf(8.0);
        }
    } else {
        // LIST A-Z VIEW (Virtualized for 60-240 FPS with hundreds of apps)
        let row_h = sf(38.0);
        let row_step = sf(40.0);
        let n = filtered.len();
        let first = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(n);
        let last = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(n);
        let mut prev_ch = if first > 0 {
            filtered
                .get(first - 1)
                .and_then(|&oi| all_meta.get(oi as usize))
                .map(|m| m.group_ch)
                .unwrap_or('\0')
        } else {
            '\0'
        };
        for idx_f in first..last {
            let orig_i = filtered[idx_f];
            let (Some(&rf), Some(&meta)) = (all_refs.get(orig_i as usize), all_meta.get(orig_i as usize)) else {
                continue;
            };
            let starts = meta.group_ch != prev_ch;
            prev_ch = meta.group_ch;
            let y = list_top + cy + idx_f as f32 * row_step - scroll_f;
            draw_all_list_row(
                orig_i,
                rf,
                if starts { Some(meta.group) } else { None },
                m,
                content_r,
                y,
                row_h,
                list_top,
                list_bottom,
                decode_px,
            );
        }
        // Prefetch 2 icons just below the viewport fold
        for idx_f in last..(last + 2).min(n) {
            let orig_i = filtered[idx_f];
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                if rf.kind == 0 {
                    super::start::start_icon_want(rf.reference, decode_px);
                }
            }
        }
        cy += n as f32 * row_step + sf(14.0);
    }

    drop(all_meta);
    drop(all_refs);
    ST_UNIFIED_TOTAL_H.set(cy);

    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }

    // Sticky A-Z Vertical Jump Rail on right edge of left column (List A-Z mode)
    if show_az_rail {
        let letter_h = (list_bottom - list_top) / 26.0;
        let letter_x = lx1 - rail_w;
        let tf_xsc = TF_XSC.borrow();
        for (i, &letter) in super::start::ALPHA_LABELS.iter().enumerate() {
            let y = list_top + i as f32 * letter_h;
            pan_hover(letter_x, y, lx1, y + letter_h, sf(4.0), PAN_ID_START_ALPHA + i as i32);
            text(letter, tf_xsc.as_ref(), letter_x, y, lx1, y + letter_h, p.sub2, 1.0);
        }
    } else if cy > view_h {
        // Thin vertical scroll thumb in Grid/Category mode
        let track_h = list_bottom - list_top;
        let thumb_h = (track_h * (view_h / cy)).clamp(sf(28.0), track_h);
        let frac = (scroll_f / (cy - view_h).max(1.0)).clamp(0.0, 1.0);
        let ty = list_top + frac * (track_h - thumb_h);
        fill_rr(lx1 - sf(4.0), ty, lx1, ty + thumb_h, sf(2.0), p.sub2, 0.55);
    }
}

// ---------------------------------------------------------------------------
// Main Start Menu Entry Point
// ---------------------------------------------------------------------------

pub fn start_draw(w: f32, h: f32) {
    start_build_lists();
    let m = sf(20.0);
    let top = sf(18.0);
    let col_gap = sf(18.0);
    let collapsed = ST_SIDE_COLLAPSED.get() || side_hub_hidden_by_ini();
    let show_side = !collapsed || ST_Q_LEN.get() != 0;
    let hub_w = if show_side { sf(254.0).min((w - m * 2.0) * 0.34) } else { 0.0 };
    let lx1 = if show_side { w - m - hub_w - col_gap } else { w - m };
    let px0 = w - m - hub_w;
    let px1 = w - m;
    let body_bot = h - sf(66.0);
    let foot_t = h - sf(58.0);
    let p = PALETTE.borrow();

    // Top search pill (plus expand Hub pill when collapsed)
    let search_r = if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        lx1 - sf(72.0)
    } else {
        lx1
    };
    let search_h = sf(42.0);
    fill_rr(m, top, search_r, top + search_h, sf(21.0), p.chip, 1.0);
    stroke_rr(
        m,
        top,
        search_r,
        top + search_h,
        sf(21.0),
        if ST_Q_LEN.get() > 0 { p.accent } else { p.sep },
        if ST_Q_LEN.get() > 0 { 0.75 } else { 0.95 },
        sf(1.1),
    );
    pan_hover(m, top, search_r, top + search_h, sf(21.0), PAN_ID_START_Q);
    glyph(0xE721, TF_GLYPH.borrow().as_ref(), m + sf(21.0), top + search_h * 0.5, sf(9.5), p.sub, 1.0);
    start_query_draw(m, top, search_r);

    if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        let ex0 = search_r + sf(8.0);
        fill_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.chip, 1.0);
        stroke_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.sep, 0.9, sf(1.0));
        pan_hover(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), PAN_ID_START_SIDE_COLLAPSE);
        text("\u{00AB} Hub", TF_XSC.borrow().as_ref(), ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), p.text, 1.0);
    }

    if ST_Q_LEN.get() != 0 {
        let sec_y = top + sf(56.0);
        let mut y = sec_y;
        let list_bot = body_bot;
        let n_hits = ST_N_HITS.get();
        if n_hits != 0 {
            text("Best match", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
            y += sf(24.0);
            st_res_row(0, m, y, lx1, y + sf(64.0), true);
            y += sf(64.0) + sf(12.0);
            if n_hits > 1 {
                text("Apps & Results", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
                y += sf(24.0);
            }
            let rh = sf(40.0);
            let fit = ((list_bot - sf(52.0) - y) / (rh + sf(2.0))) as i32;
            let sel = ST_SEL.get();
            let mut first = 1;
            if fit > 0 && sel < n_hits && sel >= first + fit {
                first = sel - fit + 1;
            }
            for k in first..n_hits.min(first + fit) {
                st_res_row(k, m, y, lx1, y + rh, false);
                y += rh + sf(2.0);
            }
        } else {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No matching apps" };
            text(note, TF_S.borrow().as_ref(), m, y, lx1, y + sf(20.0), p.sub, 1.0);
            y += sf(30.0);
        }
        y += sf(6.0);
        fill_rr(m + sf(10.0), y, lx1 - sf(10.0), y + 1.0, 0.0, p.sep, 1.0);
        y += sf(8.0);
        st_res_row(n_hits, m, y, lx1, y + sf(40.0), false);
        st_preview(px0, top, px1, body_bot);
        start_footer(w, m, foot_t);
        if ST_POWER.get() != 0 {
            start_power_menu(w, h, m, foot_t);
        }
        return;
    }

    // Unified Scrollable Left Column (Pinned + Pin Folders -> Recommended -> All)
    let list_top = top + search_h + sf(12.0);
    start_unified_left_draw(m, lx1, list_top, body_bot);

    // Sticky Collapsible Right Hub
    if show_side {
        start_right_hub(px0, top, px1, body_bot);
    }

    // Bottom Footer Bar
    start_footer(w, m, foot_t);

    // Floating Inline Pin Folder Popup (above everything except power menu)
    if ST_OPEN_FOLDER.get() >= 0 {
        start_folder_popup_draw(w, h, m, lx1);
    }

    // Power Menu Popup
    if ST_POWER.get() != 0 {
        start_power_menu(w, h, m, foot_t);
    }
}
