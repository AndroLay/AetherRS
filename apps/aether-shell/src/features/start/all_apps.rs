//! The list of all programs: order, letters, categories, filters, pinning from it.

use std::collections::HashSet;
use aether_core::few::SortFew;
use aether_shell_rt::bar::{MAXAPPS, PAN};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::w12_invalidate;
use super::pan_uri;
use super::home::start_lists_invalidate;
use super::index::st_idx_target;
use super::open::start_pick;
use super::state::{START, ST_APP_INDEX_MAX};

const ST_ALLAPP_MAX: i32 = ST_APP_INDEX_MAX + MAXAPPS;

/// A row of all apps. `kind` 0 = the shell:AppsFolder index, 1 = a special app of apps.txt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StAllAppRef {
    pub kind: i32,
    pub reference: i32,
}

/// Precomputed display metadata for one All Apps row (zero heap allocations in the render loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StAllRowMeta {
    pub group: &'static str,
    pub group_ch: char,
    pub starts_group: bool,
}

pub(super) const ALPHA_LABELS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
    "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
];

/// Map a lowercased leading character to its static group header (`"A"`..`"Z"` or `"#"`).
fn st_group_label(c: char) -> (&'static str, char) {
    if c.is_ascii_alphabetic() {
        let up = c.to_ascii_uppercase();
        let idx = (up as u8 - b'A') as usize;
        (ALPHA_LABELS[idx], up)
    } else {
        ("#", '#')
    }
}

static ST_ALL_IDX_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static ST_ALL_N_APPS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Forgets the list of all apps. `ST_ALL_N_APPS` is only a cache key (the number of APPS on the taskbar), never the
/// number of rows.
pub(super) fn st_all_len() -> i32 {
    START.all.borrow().len() as i32
}

pub(super) fn st_all_apps_invalidate() {
    ST_ALL_IDX_GEN.set(-1);
    ST_ALL_N_APPS.set(-1);
}

/// Zero-copy access to the display name of an All Apps row without cloning per frame.
pub(super) fn st_all_app_with_name<R>(r: StAllAppRef, f: impl FnOnce(&str) -> R) -> R {
    if r.kind == 0 {
        let idx = START.index.borrow();
        let s = idx.get(r.reference as usize).map_or("", |e| e.name.as_str());
        f(s)
    } else {
        let apps = APPS.borrow();
        let s = apps.get(r.reference as usize).map_or("", |a| a.name.as_str());
        f(s)
    }
}

/// Builds the list of all apps: the shell:AppsFolder index, then apps.txt without duplicates (case ignored), sorted
/// by name. Skipped while the cached list is still right.
pub(super) fn st_all_apps_ensure() {
    let napps = crate::features::dock::parts::apps_count();
    if ST_ALL_IDX_GEN.get() == START.index_round.get() && ST_ALL_N_APPS.get() == napps {
        return;
    }
    // (name in lower case, reference). `seen` is only used to find duplicates from apps.txt.
    let mut list: Vec<(String, StAllAppRef)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    {
        let idx = START.index.borrow();
        for (i, e) in idx.iter().enumerate().take(ST_APP_INDEX_MAX as usize) {
            let key = e.name.to_lowercase();
            seen.insert(key.clone());
            list.push((key, StAllAppRef { kind: 0, reference: i as i32 }));
        }
    }
    {
        let apps = APPS.borrow();
        for (i, a) in apps.iter().enumerate().take(napps.clamp(0, MAXAPPS) as usize) {
            if list.len() >= ST_ALLAPP_MAX as usize {
                break;
            }
            if a.name.is_empty() {
                continue;
            }
            let key = a.name.to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key.clone());
            list.push((key, StAllAppRef { kind: 1, reference: i as i32 }));
        }
    }
    list.sort_few_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.kind.cmp(&b.1.kind))
            .then(a.1.reference.cmp(&b.1.reference))
    });
    let n = list.len();
    let mut refs = Vec::with_capacity(n);
    let mut meta = Vec::with_capacity(n);
    let mut prev_ch = '\0';
    for (key, r) in list {
        let first = key.chars().next().unwrap_or('\0');
        let (group, group_ch) = st_group_label(first);
        let starts_group = group_ch != prev_ch;
        prev_ch = group_ch;
        refs.push(r);
        meta.push(StAllRowMeta { group, group_ch, starts_group });
    }
    *START.all.borrow_mut() = refs;
    *START.all_rows.borrow_mut() = meta;
    ST_ALL_IDX_GEN.set(START.index_round.get());
    ST_ALL_N_APPS.set(napps);
    if n == 0 {
        START.all_selected.set(-1);
    } else {
        let sel = START.all_selected.get();
        if sel < 0 || (sel as usize) >= n {
            START.all_selected.set(0);
        }
    }
}

/// The parsing name of a row of all apps. None out of range.
pub(super) fn st_all_app_parsing_name(index: i32) -> Option<String> {
    let r = START.all.borrow().get(index as usize).copied()?;
    if r.kind == 0 {
        let idx = START.index.borrow();
        let e = idx.get(r.reference as usize)?;
        return Some(st_idx_target(&e.id));
    }
    let apps = APPS.borrow();
    let a = apps.get(r.reference as usize)?;
    if !a.aumid.is_empty() {
        return Some(format!("shell:AppsFolder\\{}", a.aumid));
    }
    Some(if a.launch.is_empty() {
        a.exe.clone()
    } else {
        a.launch.clone()
    })
}

/// Opens a row of all apps. Special apps open through `start_pick`.
pub(super) fn st_all_app_open(index: i32) {
    let Some(r) = START.all.borrow().get(index as usize).copied() else {
        return;
    };
    if r.kind == 1 {
        start_pick(r.reference);
        return;
    }
    // Only rows of the index (kind 0) count in that list; the others count in `APPS`.
    let name = match r.kind {
        0 => START.index.borrow().get(r.reference as usize).map(|e| e.name.clone()).unwrap_or_default(),
        _ => String::new(),
    };
    let Some(uri) = st_all_app_parsing_name(index) else {
        return;
    };
    panel_close();
    if !name.is_empty() && aether_shell_core::programs::apps::open_builtin_by_name(&name) {
        return;
    }
    pan_uri(&uri);
}

static ST_FILTER_CACHE: SyncCell<RefCell<(i32, i32, usize, Vec<i32>)>> =
    SyncCell::new(RefCell::new((-1, -1, 0, Vec::new())));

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

pub(super) fn app_category_name(name: &str) -> &'static str {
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

pub(super) fn filtered_all_indices() -> Vec<i32> {
    let filter = START.filter.get();
    let gen = START.index_round.get();
    let all = START.all.borrow();
    let len = all.len();
    {
        let cache = ST_FILTER_CACHE.borrow();
        if cache.0 == gen && cache.1 == filter && cache.2 == len {
            return cache.3.clone();
        }
    }
    let mut out = Vec::with_capacity(len);
    for (i, &rf) in all.iter().enumerate() {
        if app_matches_filter(rf, filter) {
            out.push(i as i32);
        }
    }
    *ST_FILTER_CACHE.borrow_mut() = (gen, filter, len, out.clone());
    out
}

pub(super) fn is_all_row_pinned(all_idx: i32) -> bool {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return false;
    };
    let ident = crate::features::dock::pins::ident_from_parsing(&parsing);
    let (in_start, _) = crate::features::dock::pins::ident_pin_state(&ident);
    in_start
}

pub(super) fn toggle_pin_all_row(all_idx: i32) {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return;
    };
    let ident = crate::features::dock::pins::ident_from_parsing(&parsing);
    crate::features::dock::pins::start_pin_toggle_ident(&ident);
    start_lists_invalidate();
    if !PAN.get().0.is_null() {
        let _ = w12_invalidate(PAN.get(), None, false);
    }
}
