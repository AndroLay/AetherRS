//! Which program the right mouse button or the menu key is on, and showing its menu.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{CMF_EXTENDEDVERBS, CMF_NORMAL};
use aether_shell_core::menu_link::What;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_START};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::s;
use crate::features::panel_area::pan_hit_at;
use crate::features::panel_area::ids::{
    PAN_ID_START_ALL_APP, PAN_ID_START_ALL_MENU, PAN_ID_START_PIN, PAN_ID_START_REC, PAN_ID_START_RES, PAN_MARGIN,
    START_CONTEXT_MENU_OPEN,
};
use crate::ui_logic::{W12StartContextRef, W12_CTX_APP, W12_CTX_SEARCH_RESULT, w12_start_context_from_hit};
use super::all_apps::{st_all_app_parsing_name, st_all_len};
use super::app_menu::{ctx_app, menu_build, menu_run, take_own_verbs};
use super::home_keys::HOME_REC_MAX;
use super::index::st_idx_target;
use super::results::{ST_HIT_APP_INDEX, ST_HIT_APP_LIST, ST_HIT_FILE, StHit, st_fs_result, st_wide_to_string};
use super::state::{START, ST_ALL_APPS_MODE, ST_Q_LEN};

/// Menu messages passed on by Start's window procedure. True when handled.
pub fn start_context_menu_message(_h: HWND, m: u32, wp: WPARAM, _lp: LPARAM, result: &mut LRESULT) -> bool {
    let ours = crate::shell::foreign_menu::on_message(m, wp);
    if ours {
        *result = LRESULT(0);
    }
    ours
}

/// What a panel id refers to.
fn start_context_ref(hit: i32) -> W12StartContextRef {
    w12_start_context_from_hit(
        hit,
        PAN_ID_START_PIN,
        PAN_ID_START_REC,
        PAN_ID_START_RES,
        crate::features::dock::parts::apps_count(),
        START.found.count.get(),
    )
}

/// A FILE row in Start's list.
fn start_context_is_file(hit: i32) -> bool {
    let r = start_context_ref(hit);
    if r.kind != W12_CTX_SEARCH_RESULT || r.index < 0 || r.index >= START.found.count.get() {
        return false;
    }
    let hits = START.found.hits.borrow();
    hits.get(r.index as usize).is_some_and(|h| h.kind == ST_HIT_FILE)
}

/// A program's parsing name: the AUMID, or the launch/exe path.
fn start_app_parsing_name(index: usize) -> Option<String> {
    let apps = APPS.borrow();
    let app = apps.get(index)?;
    if !app.aumid.is_empty() {
        return Some(format!("shell:AppsFolder\\{}", app.aumid));
    }
    let name = if app.launch.is_empty() { &app.exe } else { &app.launch };
    if name.is_empty() {
        None
    } else {
        Some(name.clone())
    }
}

/// The parsing name behind a panel id.
fn start_context_parsing_name(hit: i32) -> Option<String> {
    if hit >= PAN_ID_START_ALL_APP && hit - PAN_ID_START_ALL_APP < st_all_len() {
        return st_all_app_parsing_name(hit - PAN_ID_START_ALL_APP);
    }
    let r = start_context_ref(hit);
    if r.kind == W12_CTX_APP {
        if r.index < 0 || r.index >= crate::features::dock::parts::apps_count() {
            return None;
        }
        return start_app_parsing_name(r.index as usize);
    }
    if r.kind != W12_CTX_SEARCH_RESULT || r.index < 0 || r.index >= START.found.count.get() {
        return None;
    }
    let sh: StHit = *START.found.hits.borrow().get(r.index as usize)?;
    match sh.kind {
        ST_HIT_FILE => {
            // The full path of a file from the file search.
            let fs = st_fs_result()?;
            if sh.reference < 0 || sh.reference >= fs.n {
                return None;
            }
            let path = st_wide_to_string(&fs.path[sh.reference as usize]);
            if path.is_empty() {
                None
            } else {
                Some(path)
            }
        }
        ST_HIT_APP_INDEX => {
            let ix = sh.reference;
            let id = {
                let list = START.index.borrow();
                if ix < 0 || (ix as usize) >= list.len() {
                    return None;
                }
                list[ix as usize].id.clone()
            };
            if id.is_empty() {
                None
            } else {
                Some(st_idx_target(&id))
            }
        }
        ST_HIT_APP_LIST => {
            if sh.reference < 0 || sh.reference >= crate::features::dock::parts::apps_count() {
                return None;
            }
            start_app_parsing_name(sh.reference as usize)
        }
        _ => None,
    }
}

/// The middle of a row in screen coordinates.
fn start_context_hit_center(hit: i32) -> Option<POINT> {
    let pan = PAN.get();
    if pan.0.is_null() {
        return None;
    }
    let mut wr = RECT::default();
    if unsafe { GetWindowRect(pan, &mut wr) }.is_err() {
        return None;
    }
    let r = crate::features::panel_area::box_of(hit)?;
    let pm = s(PAN_MARGIN as f32);
    Some(POINT {
        x: wr.left + pm + ((r.left + r.right) * 0.5) as i32,
        y: wr.top + pm + ((r.top + r.bottom) * 0.5) as i32,
    })
}

/// The id of the row selected with the keyboard.
fn start_keyboard_context_hit() -> Option<i32> {
    let sel = START.all_selected.get();
    if ST_ALL_APPS_MODE.get() && ST_Q_LEN.get() == 0 && sel >= 0 && sel < st_all_len() {
        return Some(PAN_ID_START_ALL_APP + sel);
    }
    let sel = START.found.selected.get();
    if ST_Q_LEN.get() != 0 && sel >= 0 && sel < START.found.count.get() {
        return Some(PAN_ID_START_RES + sel);
    }
    // Focus on the home page: Pinned or Recent, in the order of start_draw::home_app_at.
    let home = START.home_selected.get();
    if ST_Q_LEN.get() == 0 && home >= 0 {
        let pins = START.lists.pinned.borrow().len() as i32;
        if home < pins {
            return Some(PAN_ID_START_PIN + START.lists.pinned.borrow()[home as usize]);
        }
        let k = home - pins;
        let rec = START.lists.recent.borrow().get(k as usize).copied();
        if k < HOME_REC_MAX {
            return rec.map(|ai| PAN_ID_START_REC + ai);
        }
    }
    None
}

/// Shows the right-click menu for `parsing`, then runs the chosen command. Ours: Open, as administrator, pin to
/// Start/taskbar, location, uninstall. "More options" holds what Windows and other programs offer.
fn start_context_track(owner: HWND, pt: POINT, parsing: &str, file_hit: bool) {
    // Set first: nothing may open a second menu while the entries of other programs are being read.
    START_CONTEXT_MENU_OPEN.set(true);
    let asked = crate::shell::foreign_menu::ask(What::Name(parsing.to_string()), CMF_NORMAL | CMF_EXTENDEDVERBS);
    let app = ctx_app(parsing, file_hit);
    let answer = asked.wait(std::time::Duration::from_millis(2500));
    let replaced = matches!(answer, Err(crate::shell::foreign_menu::NoMenu::Replaced));
    let (_open, mut others) = answer.ok().unzip();
    let sv = others.as_mut().map(|v| take_own_verbs(v, file_hit)).unwrap_or_default();
    // Start may have been closed while the entries were read.
    let still_open = PANEL_OPEN.get() == PN_START && !replaced;
    // SAFETY: new menus; `sub` belongs to `m` once it is added.
    let Some((m, sub)) = still_open.then(|| unsafe { CreatePopupMenu().ok().zip(CreatePopupMenu().ok()) }).flatten() else {
        return START_CONTEXT_MENU_OPEN.set(false);
    };
    crate::shell::foreign_menu::fill(sub, others.as_deref().unwrap_or_default());
    menu_build(m, &app, &sv, Some(sub));
    // An empty submenu isn't added to m, so it is destroyed here.
    if unsafe { GetMenuItemCount(Some(sub)) } <= 0 {
        let _ = unsafe { DestroyMenu(sub) };
    }
    let _ = unsafe { SetForegroundWindow(owner) };
    let before = unsafe { GetForegroundWindow() };
    let flags = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_LEFTALIGN.0;
    let command = crate::shell::menu::track_menu_ex(m, owner, pt, flags) as u32;
    START_CONTEXT_MENU_OPEN.set(false);
    let _ = unsafe { DestroyMenu(m) };
    let mut invoke_shell = |id: u32| crate::shell::foreign_menu::run(id, pt);
    if command >= 0x9000 {
        menu_run(command, &app, parsing, &sv, &mut invoke_shell);
    } else if command != 0 {
        invoke_shell(command);
        panel_close();
    } else if before == owner && unsafe { GetForegroundWindow() } != owner && PANEL_OPEN.get() == PN_START {
        panel_close();
    }
}

/// Opens the right-click menu of a Start row at screen point `(x, y)`; `(-1, -1)` means from the keyboard.
pub fn start_context_menu(owner: HWND, x: i32, y: i32) -> bool {
    if PANEL_OPEN.get() != PN_START || START_CONTEXT_MENU_OPEN.get() {
        return false;
    }
    let (hit, pt) = if x == -1 && y == -1 {
        let Some(h) = start_keyboard_context_hit() else {
            return false;
        };
        let Some(c) = start_context_hit_center(h) else {
            return false;
        };
        (h, c)
    } else {
        let mut client = POINT { x, y };
        if !unsafe { ScreenToClient(owner, &mut client) }.as_bool() {
            return false;
        }
        (pan_hit_at(client.x, client.y), POINT { x, y })
    };
    let Some(parsing) = start_context_parsing_name(hit) else {
        return false;
    };
    // Worked out before the menu opens.
    let file_hit = start_context_is_file(hit);

    let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninitialize = co.is_ok();
    if co.is_err() && co != RPC_E_CHANGED_MODE {
        return false;
    }
    start_context_track(owner, pt, &parsing, file_hit);
    if uninitialize {
        unsafe { CoUninitialize() };
    }
    true
}

/// Opens the native context menu for an All Apps entry when its inline `...` button is clicked.
pub(super) fn start_context_menu_for_all_idx(owner: HWND, idx: i32) -> bool {
    if PANEL_OPEN.get() != PN_START || START_CONTEXT_MENU_OPEN.get() {
        return false;
    }
    let Some(parsing) = st_all_app_parsing_name(idx) else {
        return false;
    };
    let pt = start_context_hit_center(PAN_ID_START_ALL_MENU + idx)
        .or_else(|| start_context_hit_center(PAN_ID_START_ALL_APP + idx))
        .unwrap_or(POINT { x: 200, y: 200 });
    let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninitialize = co.is_ok();
    if co.is_err() && co != RPC_E_CHANGED_MODE {
        return false;
    }
    start_context_track(owner, pt, &parsing, false);
    if uninitialize {
        unsafe { CoUninitialize() };
    }
    true
}
