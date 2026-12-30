//! Order, icons, and what Windows shows or hides in folders.

use windows::Win32::Foundation::{LPARAM, POINT, PROPERTYKEY, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{
    FOLDERVIEWMODE, FVM_DETAILS, FVM_ICON, FVM_LIST, FVM_TILE, SHELLSTATEA,
    SHGetSetSettings, SSF_AUTOCHECKSELECT, SSF_MASK, SSF_SHOWALLOBJECTS, SSF_SHOWEXTENSIONS,
};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

use crate::files::chrome;
use crate::files::nav::refresh::fm_refresh_selection;
use crate::files::state::{FmWin, SORT_LABEL};
use crate::files::view::mode::apply_folder_view_mode;
use crate::files::view::sort::{fm_apply_sort, fm_sort_key};
use crate::files::win::{fm_active, fm_current_view, fm_folder_view, fm_status, reg_dword};
use crate::fm_logic::{w12_fm_sort_next, W12FC_SORT, W12FC_VIEW};
use crate::wide::{pcw, to_wide_z};

/// Sort column menu; the choice is applied to the active folder right away (FmBarCommand SORT).
/// 2026-11-24: like Windows 11 Explorer, plus Ascending/Descending and a "Group by" submenu (IFolderView2::SetGroupBy).
pub(crate) fn fm_sort_menu(w: &mut FmWin) {
    use crate::files::menus::popup::{FmMenuItem, show_animated_menu};
    let Some(t) = fm_active(w) else { return };
    let sort = t.sort;
    let fv = fm_folder_view(t);
    let mut group = -1i32;
    if let Some(fv) = fv.as_ref() {
        let mut key = PROPERTYKEY::default();
        let mut asc = windows::core::BOOL(1);
        if unsafe { fv.GetGroupBy(&mut key, Some(&mut asc)) }.is_ok() {
            group = (0..SORT_LABEL.len() as i32).find(|&c| fm_sort_key(c) == key).unwrap_or(-1);
        }
    }
    let mut items = Vec::new();
    for (i, label) in SORT_LABEL.iter().enumerate() {
        items.push(FmMenuItem::action(100 + i, "\u{E8CB}", *label, "", i as i32 == sort.col, true));
    }
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(110, "\u{E74A}", "Ascending", "", sort.col >= 0 && !sort.desc, true));
    items.push(FmMenuItem::action(111, "\u{E74B}", "Descending", "", sort.col >= 0 && sort.desc, true));
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::header("Group by"));
    for (i, label) in SORT_LABEL.iter().enumerate() {
        items.push(FmMenuItem::action(120 + i, "", *label, "", i as i32 == group, true));
    }
    items.push(FmMenuItem::action(124, "", "(None)", "", group < 0, true));

    let r = chrome::cmd_rect(w, W12FC_SORT as usize);
    let mut pt0 = POINT { x: r.left, y: r.top };
    let mut pt1 = POINT { x: r.right, y: r.bottom };
    let _ = unsafe { ClientToScreen(w.h, &mut pt0) };
    let _ = unsafe { ClientToScreen(w.h, &mut pt1) };
    let Some(id) = show_animated_menu(w.h, w.dark, w.accent, RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y }, items) else {
        return;
    };
    let id = id as i32;
    match id {
        100..=103 => {
            if let Some(t) = fm_active(w) {
                let col = id - 100;
                t.sort = if col == t.sort.col { t.sort } else { w12_fm_sort_next(t.sort, col) };
            }
            fm_apply_sort(w);
        }
        110 | 111 => {
            if let Some(t) = fm_active(w) {
                if t.sort.col < 0 {
                    t.sort.col = 0;
                }
                t.sort.desc = id == 111;
            }
            fm_apply_sort(w);
        }
        120..=124 => {
            if let Some(fv) = fv {
                let key = if id == 124 { PROPERTYKEY::default() } else { fm_sort_key(id - 120) };
                if unsafe { fv.SetGroupBy(&key, true) }.is_err() {
                    fm_status(w, "Grouping is not supported in this folder", true);
                }
            }
        }
        _ => {}
    }
}

/// View mode menu (FmBarCommand VIEW) using smooth animated Win11 Fluent popup.
pub(crate) fn fm_view_menu(w: &mut FmWin) {
    use crate::files::menus::view::{ADV_CHECK, ADV_COMPACT, ADV_EXT, ADV_HIDDEN, adv_on};
    use crate::files::menus::popup::{FmMenuItem, show_animated_menu};
    use windows::Win32::UI::Shell::{FVM_CONTENT, FVM_SMALLICON};
    const MODES: [(&str, &str, FOLDERVIEWMODE, i32); 8] = [
        ("Extra large icons", "\u{E80A}", FVM_ICON, 256),
        ("Large icons", "\u{E80A}", FVM_ICON, 96),
        ("Medium icons", "\u{E80A}", FVM_ICON, 48),
        ("Small icons", "\u{E80A}", FVM_SMALLICON, 16),
        ("List", "\u{EA37}", FVM_LIST, 16),
        ("Details", "\u{E8FD}", FVM_DETAILS, 16),
        ("Tiles", "\u{ECA5}", FVM_TILE, 48),
        ("Content", "\u{E8B3}", FVM_CONTENT, 32),
    ];
    let fv = fm_active(w).and_then(|t| fm_folder_view(t));
    let (cur_mode, cur_size) = match fv.as_ref() {
        Some(fv) => {
            let mut m = FOLDERVIEWMODE(0);
            let mut sz = 0i32;
            let _ = unsafe { fv.GetViewModeAndIconSize(&mut m, &mut sz) };
            (m, sz)
        }
        None => (FOLDERVIEWMODE(0), 0),
    };
    let mut checked = -1i32;
    for (i, (_, _, m, sz)) in MODES.iter().enumerate() {
        if cur_mode == FVM_ICON {
            if cur_size <= 24 && *m == FVM_SMALLICON {
                checked = i as i32;
                break;
            }
            if *m == FVM_ICON {
                let want = if cur_size >= 176 { 256 } else if cur_size >= 72 { 96 } else { 48 };
                if *sz == want {
                    checked = i as i32;
                    break;
                }
            }
        } else if *m == cur_mode {
            checked = i as i32;
            break;
        }
    }
    let mut items = Vec::new();
    for (i, (label, glyph, _, _)) in MODES.iter().enumerate() {
        items.push(FmMenuItem::action(200 + i, glyph, *label, "", i as i32 == checked, true));
    }
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::action(220, "\u{E71D}", "Compact view", "", adv_on(ADV_COMPACT), true));
    items.push(FmMenuItem::sep());
    items.push(FmMenuItem::header("Show"));
    items.push(FmMenuItem::action(232, "", "Item check boxes", "", adv_on(ADV_CHECK), true));
    items.push(FmMenuItem::action(233, "", "File name extensions", "", adv_on(ADV_EXT), true));
    items.push(FmMenuItem::action(234, "", "Hidden items", "", adv_on(ADV_HIDDEN), true));

    let r = chrome::cmd_rect(w, W12FC_VIEW as usize);
    let mut pt0 = POINT { x: r.left, y: r.top };
    let mut pt1 = POINT { x: r.right, y: r.bottom };
    let _ = unsafe { ClientToScreen(w.h, &mut pt0) };
    let _ = unsafe { ClientToScreen(w.h, &mut pt1) };
    let Some(id) = show_animated_menu(w.h, w.dark, w.accent, RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y }, items) else {
        return;
    };
    let id = id as i32;
    match id {
        200..=207 => {
            let (_, _, m, sz) = MODES[(id - 200) as usize];
            if let Some(fv) = fv {
                apply_folder_view_mode(&fv, m, sz);
            }
            w.view_mode = m.0;
            w.view_icon_sz = sz;
            fm_refresh_selection(w);
            crate::files::view::memory::fill_soon(w.h);
            let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
        }
        220 => toggle_adv(w, ADV_COMPACT),
        232 => toggle_adv(w, ADV_CHECK),
        233 => toggle_adv(w, ADV_EXT),
        234 => toggle_adv(w, ADV_HIDDEN),
        _ => {}
    }
}

/// Apply a view mode to the active folder (FmApplyView): 0 details, 1 list, 2 medium icons, 3 large icons, 4 tiles.
pub(crate) fn fm_apply_view(w: &mut FmWin, mode: i32) {
    let view = match fm_active(w) {
        Some(t) => fm_folder_view(t),
        None => None,
    };
    let Some(fv) = view else {
        return;
    };
    let (vm, size) = match mode {
        1 => (FVM_LIST, -1),
        2 => (FVM_ICON, 48),
        3 => (FVM_ICON, 96),
        4 => (FVM_TILE, -1),
        _ => (FVM_DETAILS, -1),
    };
    apply_folder_view_mode(&fv, vm, size);
    fm_refresh_selection(w);
    crate::files::view::memory::fill_soon(w.h);
    let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
}

const ADV_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
/// Explorer\Advanced settings: (value name, value when on, value when off, default).
pub(crate) const ADV_HIDDEN: usize = 0;
pub(crate) const ADV_EXT: usize = 1;
pub(crate) const ADV_CHECK: usize = 2;
pub(crate) const ADV_COMPACT: usize = 3;

const ADV: [(&str, u32, u32, u32); 4] =
    [("Hidden", 1, 2, 2), ("HideFileExt", 0, 1, 1), ("AutoCheckSelect", 1, 0, 0), ("UseCompactMode", 1, 0, 0)];

/// SHELLSTATE bits for settings that have an SSF_*: (mask, bitfield 1 or 2, bit). Compact (UseCompactMode) has none.
fn adv_ssf(which: usize) -> Option<(SSF_MASK, bool, i32)> {
    match which {
        ADV_HIDDEN => Some((SSF_SHOWALLOBJECTS, true, 1 << 0)),
        ADV_EXT => Some((SSF_SHOWEXTENSIONS, true, 1 << 1)),
        ADV_CHECK => Some((SSF_AUTOCHECKSELECT, false, 1 << 3)),
        _ => None,
    }
}

pub(crate) fn adv_on(which: usize) -> bool {
    if let Some((mask, first, bit)) = adv_ssf(which) {
        let mut ss = SHELLSTATEA::default();
        unsafe { SHGetSetSettings(Some(&mut ss), mask, false) };
        let v = if first { ss._bitfield1 } else { ss._bitfield2 };
        return v & bit != 0;
    }
    let (name, on, _, def) = ADV[which.min(ADV.len() - 1)];
    reg_dword(HKEY_CURRENT_USER, ADV_KEY, name).unwrap_or(def) == on
}

/// Change Explorer view settings (hidden items, extensions, check boxes, compact) like Explorer's View menu.
/// Those with an SSF_* go through SHGetSetSettings (registry + shell cache + broadcast, same as Explorer).
pub(crate) fn toggle_adv(w: &mut FmWin, which: usize) {
    let which = which.min(ADV.len() - 1);
    if let Some((mask, first, bit)) = adv_ssf(which) {
        let mut ss = SHELLSTATEA::default();
        unsafe { SHGetSetSettings(Some(&mut ss), mask, false) };
        if first {
            ss._bitfield1 ^= bit;
        } else {
            ss._bitfield2 ^= bit;
        }
        unsafe { SHGetSetSettings(Some(&mut ss), mask, true) };
        if let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) {
            let _ = unsafe { sv.Refresh() };
        }
        return;
    }
    let (name, on, off, _) = ADV[which];
    let val = if adv_on(which) { off } else { on };
    let key = to_wide_z(ADV_KEY);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&key), None, KEY_SET_VALUE, &mut hk) }.is_err() {
        fm_status(w, "The setting could not be changed", true);
        return;
    }
    let n = to_wide_z(name);
    let _ = unsafe { RegSetValueExW(hk, pcw(&n), None, REG_DWORD, Some(&val.to_le_bytes())) };
    let _ = unsafe { RegCloseKey(hk) };
    // Explorer broadcasts "ShellState"; folder views (aetherfiles' too) re-read the settings.
    let s = to_wide_z("ShellState");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(s.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    if let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) {
        let _ = unsafe { sv.Refresh() };
    }
}
