//! The desktop icons: read again, arranged, sorted, hidden. Changes come through SHChangeNotifyRegister (shell messages; an
//! own ReadDirectoryChangesW once leaked requests and froze the PC).

use std::collections::HashSet;
use std::ffi::c_void;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_PublicDesktop, SHCNRF_SOURCE, SHChangeNotifyDeregister, SHChangeNotifyEntry,
    SHChangeNotifyRegister, SHGetKnownFolderIDList, SHGetPathFromIDListW, SHParseDisplayName,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use aether_core::few::SortFew;
use aether_shell_rt::bar::{MAXPILLS, PILLS, P_TOP};
use aether_shell_rt::prelude::*;
use super::drag::{drop_target_off, ensure_drop_target};
use super::draw::{build_metrics, free_metrics, icon_bitmap, invalidate_all};
use super::items::{RECYCLE_CLSID, enumerate};
use super::rename::{begin_rename, cancel_rename};
use super::selection::select_only;
use super::slots::{find_free_slot, icon_key, load_slots_if_needed, save_slots, slots_file_path};
use super::state::{DeskIcon, desk_hwnd, state, state_mut};

/// The desktop window's timer: reloads a little after a message (joins several changes).
pub const T_DESK_RELOAD: usize = 0xD35C;

/// "Show desktop icons" (Explorer\Advanced\HideIcons = 1 hides them all).
pub fn desk_icons_hidden() -> bool {
    reg::get_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", "HideIcons") == Some(1)
}

pub fn desk_icons_set_hidden(hide: bool) {
    let _ = reg::set_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
        "HideIcons",
        u32::from(hide),
    );
    desk_icons_reload();
}

pub fn desk_toggle_hidden() {
    desk_icons_set_hidden(!desk_icons_hidden());
}

/// The logical icon size (32 small, 48 medium, 96 large) in HKCU\Software\AetherRS DeskIconSize.
pub fn desk_icon_size() -> i32 {
    match reg::our_dword("DeskIconSize") {
        32 => 32,
        96 => 96,
        _ => 48,
    }
}

pub fn desk_set_icon_size(px: i32) {
    let _ = reg::set_our_dword("DeskIconSize", px as u32);
    desk_icons_reload();
}

/// Loads list, metrics and icons again; the selection is kept by path. Called from `shell_mode::start`, "Refresh", F5
/// and shell messages.
pub fn desk_icons_reload() {
    reload(false);
}

/// Something on the desktop changed: like `desk_icons_reload`, but icons of unchanged files are kept instead of
/// being read from disk again.
pub(super) fn desk_icons_update() {
    reload(true);
}

fn file_stamp(path: &str) -> u64 {
    if path.starts_with("::") {
        return 0;
    }
    std::fs::metadata(path).map_or(0, |m| {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        t.wrapping_mul(1_099_511_628_211) ^ m.len() | 1
    })
}

fn reload(reuse: bool) {
    if state().rename.is_some() {
        // Don't replace the list during a rename; it is tried again afterwards.
        schedule_reload(400);
        return;
    }
    ensure_notify();
    ensure_drop_target();
    let m = build_metrics();
    let selected: Vec<String> = {
        let st = state();
        st.icons.iter().filter(|i| i.selected).map(|i| i.path.to_lowercase()).collect()
    };
    let found = enumerate();
    // Pictures of the icons shown now, if they still have the right size.
    let mut kept: Vec<(String, u64, HBITMAP)> = Vec::new();
    if reuse {
        let mut st = state_mut();
        if st.m.as_ref().is_some_and(|o| o.icon_px == m.icon_px) {
            for i in st.icons.iter_mut().filter(|i| i.stamp != 0 && !i.bmp.0.is_null()) {
                kept.push((i.path.to_lowercase(), i.stamp, std::mem::take(&mut i.bmp)));
            }
        }
    }
    let mut picture = |path: &str, stamp: u64, pidl: *const ITEMIDLIST| {
        let low = path.to_lowercase();
        match kept.iter().position(|k| stamp != 0 && k.1 == stamp && k.0 == low) {
            Some(k) => kept.swap_remove(k).2,
            None => icon_bitmap(pidl, m.icon_px),
        }
    };
    let fresh: Vec<DeskIcon> = found
        .into_iter()
        .map(|(label, path, pidl, attrs)| (file_stamp(&path), label, path, pidl, attrs))
        .map(|(stamp, label, path, pidl, attrs)| DeskIcon {
            bmp: picture(&path, stamp, pidl),
            stamp,
            selected: selected.contains(&path.to_lowercase()),
            label,
            path,
            pidl,
            attrs,
            x: 0,
            y: 0,
        })
        .collect();
    for (_, _, b) in kept {
        // SAFETY: bitmaps of items that are gone; nothing draws them any more.
        let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
    }
    let n = fresh.len();
    let (old_icons, old_m) = {
        let mut st = state_mut();
        let old_icons = std::mem::replace(&mut st.icons, fresh);
        let old_m = st.m.replace(m);
        st.hover = -1;
        if st.focus >= n as i32 {
            st.focus = -1;
        }
        (old_icons, old_m)
    };
    drop(old_icons);
    if let Some(om) = old_m {
        free_metrics(&om);
    }
    desk_icons_layout();
    invalidate_all();
    // A new item from the "New" menu: rename it right away.
    let want = state_mut().rename_path.take();
    if let Some(p) = want {
        let idx = state().icons.iter().position(|i| i.path.eq_ignore_ascii_case(&p));
        if let Some(i) = idx {
            select_only(i);
            begin_rename(i);
        }
    }
    log(&format!("desk: {n} desktop icons loaded"));
}

/// Drops the icons and frees everything. Called from `shell_mode::stop`.
pub fn desk_icons_clear() {
    cancel_rename();
    let (icons, m, id) = {
        let mut st = state_mut();
        let id = std::mem::take(&mut st.notify_id);
        (std::mem::take(&mut st.icons), st.m.take(), id)
    };
    if id != 0 {
        // SAFETY: the id comes from SHChangeNotifyRegister.
        let _ = unsafe { SHChangeNotifyDeregister(id) };
    }
    let h = desk_hwnd();
    drop_target_off(h);
    drop(icons);
    if let Some(m) = m {
        free_metrics(&m);
    }
}

pub(super) fn schedule_reload(ms: u32) {
    let h = desk_hwnd();
    if !h.0.is_null() {
        // SAFETY: a timer on our own desktop window.
        unsafe { SetTimer(Some(h), T_DESK_RELOAD, ms, None) };
    }
}

/// The main screen's work area (above AetherRS's bar, because of shell_work_area), in screen coordinates.
pub(super) fn work_area() -> RECT {
    let mut rc = RECT::default();
    // SAFETY: rc lives during the call.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_err() {
        rc.right = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        rc.bottom = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    }
    rc
}

/// Grid layout with persistent free-position slots (falls back to column-major auto placement for new icons).
pub fn desk_icons_layout() {
    let wa = work_area();
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let mut st = state_mut();
    let Some(m) = st.m else { return };
    load_slots_if_needed(&mut st);
    let ox = wa.left - vx + m.margin;
    let oy = wa.top - vy + m.margin;
    let rows = (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1);
    let cols = (((wa.right - wa.left) - 2 * m.margin) / m.cell_w).max(1);

    let mut occupied: HashSet<(i32, i32)> = HashSet::with_capacity(st.icons.len());
    let mut assigned: Vec<Option<(i32, i32)>> = vec![None; st.icons.len()];

    // Pass 1: honor saved positions first.
    for (idx, ic) in st.icons.iter().enumerate() {
        let k = icon_key(ic);
        if let Some(&saved) = st.slots.get(&k) {
            let pos = find_free_slot(saved, all_columns(ox, m.cell_w, cols), rows, &occupied);
            occupied.insert(pos);
            assigned[idx] = Some(pos);
        }
    }

    // A widget on the desktop would hide an icon below it. Icons somebody put there stay there.
    let widgets = widget_places(vx, vy);
    let covered = |c: i32, r: i32| {
        let (l, t) = (ox + c * m.cell_w, oy + r * m.cell_h);
        widgets.iter().any(|w| l < w.right && l + m.cell_w > w.left && t < w.bottom && t + m.cell_h > w.top)
    };
    // Pass 2: place new/unsaved icons in the first free column-major grid slot.
    for idx in 0..st.icons.len() {
        if assigned[idx].is_some() {
            continue;
        }
        let mut chosen = (0, 0);
        'outer: for c in 0..(cols + 64) {
            for r in 0..rows {
                if !occupied.contains(&(c, r)) && !covered(c, r) {
                    chosen = (c, r);
                    break 'outer;
                }
            }
        }
        occupied.insert(chosen);
        assigned[idx] = Some(chosen);
    }

    for (ic, pos) in st.icons.iter_mut().zip(assigned.into_iter()) {
        let (c, r) = pos.unwrap_or((0, 0));
        ic.x = ox + c * m.cell_w;
        ic.y = oy + r * m.cell_h;
    }
}

/// Columns up to the right end of all screens; `cols` = those of the main one.
pub(super) fn all_columns(left: i32, wide: i32, cols: i32) -> i32 {
    // SAFETY: a plain question to Windows.
    ((unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } - left) / wide.max(1)).max(cols)
}

/// Where the widgets on the desktop are, inside the desktop window.
fn widget_places(vx: i32, vy: i32) -> Vec<RECT> {
    let pills = PILLS.borrow();
    (P_TOP..MAXPILLS)
        .filter(|i| crate::features::bar_place::desk_layer(*i))
        .filter_map(|i| pills.get(i as usize))
        .filter(|p| p.shown && !p.h.0.is_null())
        .map(|p| RECT { left: p.x - vx, top: p.y - vy, right: p.x + p.w - vx, bottom: p.y + p.ht - vy })
        .collect()
}

/// Reset all saved desktop icon positions back to clean alphabetical auto-arrangement.
pub fn desk_icons_auto_arrange() {
    {
        let mut st = state_mut();
        st.slots.clear();
        st.slots_loaded = true;
    }
    let _ = std::fs::remove_file(slots_file_path());
    desk_icons_layout();
    invalidate_all();
}

pub(super) fn rows_per_column() -> i32 {
    let wa = work_area();
    let st = state();
    let Some(m) = st.m else { return 1 };
    (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1)
}

#[derive(Clone, Copy)]
enum DeskSortKey {
    Name,
    Size,
    ItemType,
    DateModified,
}

static DESK_LAST_SORT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

pub fn desk_sorted_by() -> i32 {
    DESK_LAST_SORT.get()
}

pub fn desk_sort(kind: i32) {
    DESK_LAST_SORT.set(kind);
    match kind {
        1 => desk_icons_sort_by(DeskSortKey::Size),
        2 => desk_icons_sort_by(DeskSortKey::ItemType),
        3 => desk_icons_sort_by(DeskSortKey::DateModified),
        _ => desk_icons_sort_by(DeskSortKey::Name),
    }
}

fn desk_icons_sort_by(key: DeskSortKey) {
    let slots_copy = {
        let mut st = state_mut();
        st.icons.sort_few_by(|a, b| {
            // Keep folders grouped first (Windows Explorer convention) for Name/Type.
            let af = a.is_folder();
            let bf = b.is_folder();
            match key {
                DeskSortKey::Name => bf
                    .cmp(&af)
                    .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase())),
                DeskSortKey::ItemType => {
                    let ext = |p: &str| {
                        std::path::Path::new(p)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase()
                    };
                    bf.cmp(&af)
                        .then_with(|| ext(&a.path).cmp(&ext(&b.path)))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
                DeskSortKey::Size => {
                    let sz = |p: &str| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    sz(&b.path)
                        .cmp(&sz(&a.path))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
                DeskSortKey::DateModified => {
                    let mt = |p: &str| {
                        std::fs::metadata(p)
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                    };
                    mt(&b.path)
                        .cmp(&mt(&a.path))
                        .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
                }
            }
        });
        st.slots.clear();
        if let Some(m) = st.m {
            let wa = work_area();
            let rows = (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1);
            let keys: Vec<String> = st.icons.iter().map(icon_key).collect();
            for (idx, k) in keys.into_iter().enumerate() {
                let c = (idx as i32) / rows;
                let r = (idx as i32) % rows;
                st.slots.insert(k, (c, r));
            }
        }
        st.slots.clone()
    };
    save_slots(&slots_copy);
    desk_icons_layout();
    invalidate_all();
}

/// The shell's change message to the desktop window (SHChangeNotifyRegister).
pub const WM_DESK_NOTIFY: u32 = WM_APP + 0x3D1;
// SHCNE_*
const SHCNE_CREATE: i32 = 0x2;
const SHCNE_MKDIR: i32 = 0x8;
const SHCNE_ALLEVENTS: i32 = 0x7FFF_FFFF;

fn ensure_notify() {
    let h = desk_hwnd();
    if h.0.is_null() || state().notify_id != 0 {
        return;
    }
    let mut entries: Vec<SHChangeNotifyEntry> = Vec::new();
    // SAFETY: these pidls stay alive as long as the process (SHChangeNotifyRegister refers to them); there are only
    // three.
    unsafe {
        for id in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
            if let Ok(p) = SHGetKnownFolderIDList(id, 0, None) {
                entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: false.into() });
            }
        }
        let w = to_wide_z(&format!("::{RECYCLE_CLSID}"));
        let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(pcw(&w), None, &mut p, 0, None).is_ok() && !p.is_null() {
            entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: false.into() });
        }
        if entries.is_empty() {
            return;
        }
        // SHCNRF_InterruptLevel | SHCNRF_ShellLevel: changes made by any process are reported.
        let id = SHChangeNotifyRegister(h, SHCNRF_SOURCE(0x1 | 0x2), SHCNE_ALLEVENTS, WM_DESK_NOTIFY, entries.len() as i32, entries.as_ptr());
        if id == 0 {
            log("desk: SHChangeNotifyRegister failed; the desktop updates with Refresh (F5) only");
        }
        state_mut().notify_id = id;
    }
}

pub(super) fn on_notify(wp: WPARAM, lp: LPARAM) {
    let event = lp.0 as i32;
    let recent = state().pending_new.is_some_and(|t| t.elapsed().as_secs() < 8);
    if recent && event & (SHCNE_CREATE | SHCNE_MKDIR) != 0 && wp.0 != 0 {
        // Without SHCNRF_NewDelivery: wParam points to two absolute pidls, valid during this message.
        let first = unsafe { *(wp.0 as *const *const ITEMIDLIST) };
        if !first.is_null() {
            let mut buf = [0u16; 260];
            // SAFETY: first is valid during the message; buf has 260 characters.
            if unsafe { SHGetPathFromIDListW(first, &mut buf) }.as_bool() {
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let mut st = state_mut();
                st.rename_path = Some(String::from_utf16_lossy(&buf[..n]));
                st.pending_new = None;
            }
        }
    }
    schedule_reload(250);
}
