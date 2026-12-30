//! The Win+X menu. `menu(None)` is the keyboard shortcut and uses `start_button`.
use windows::Win32::UI::Shell::ShellExecuteW;
use aether_shell_rt::bar::{ITEMS, IT_START, NBOTTOM, NITEMS, PILLS};
use aether_shell_rt::ids::WM_WINKEY;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use crate::features::start::start_power_do;
use crate::ui_logic::W12_STARTKEY_SEARCH;

// Ids of the commands.
const WX_APPS: i32 = 1;
const WX_POWER_OPTS: i32 = 2;
const WX_EVENTS: i32 = 3;
const WX_SYSTEM: i32 = 4;
const WX_DEVMGR: i32 = 5;
const WX_NETWORK: i32 = 6;
const WX_DISK: i32 = 7;
const WX_COMPMGMT: i32 = 8;
const WX_TERMINAL: i32 = 9;
const WX_TERMINAL_ADMIN: i32 = 10;
const WX_TASKMGR: i32 = 11;
const WX_SETTINGS: i32 = 12;
const WX_EXPLORER: i32 = 13;
const WX_SEARCH: i32 = 14;
const WX_RUN: i32 = 15;
const WX_DESKTOP: i32 = 16;
const WX_SWITCH: i32 = 17;
/// WX_PWR_BASE + a power code: 1 Sleep, 2 Restart, 3 Shut down, 4 Sign out.
const WX_PWR_BASE: i32 = 100;

/// ShellExecuteW with an isize result (above 32 = success). `ms-settings:` without a verb goes through `shell_open`
/// (no Explorer) and gives 33.
fn winx_open(file: &str, verb: Option<&str>) -> isize {
    if verb.is_none() && aether_shell_core::programs::apps::open_builtin(file, None) {
        return 33;
    }
    if verb.is_none() && file.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        crate::shell::open::shell_open(file);
        return 33;
    }
    let f = to_wide_z(file);
    let v = verb.map(to_wide_z);
    let vp = match &v {
        Some(w) => pcw(w),
        None => PCWSTR::null(),
    };
    // SAFETY: f and v live during the call; the strings end with a NUL.
    unsafe { ShellExecuteW(None, vp, pcw(&f), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL).0 as isize }
}

/// `WinXRun`.
fn winx_run(cmd: i32) {
    if cmd > WX_PWR_BASE && cmd <= WX_PWR_BASE + 6 {
        start_power_do(cmd - WX_PWR_BASE);
        return;
    }
    match cmd {
        WX_APPS => {
            winx_open("ms-settings:appsfeatures", None);
        }
        WX_POWER_OPTS => {
            winx_open("ms-settings:powersleep", None);
        }
        WX_EVENTS => {
            winx_open("eventvwr.msc", None);
        }
        WX_SYSTEM => {
            winx_open("ms-settings:about", None);
        }
        WX_DEVMGR => {
            winx_open("devmgmt.msc", None);
        }
        WX_NETWORK => {
            winx_open("ms-settings:network", None);
        }
        WX_DISK => {
            winx_open("diskmgmt.msc", None);
        }
        WX_COMPMGMT => {
            winx_open("compmgmt.msc", None);
        }
        WX_TERMINAL => {
            aether_shell_core::programs::terminal_shell::open_external(None, "");
        }
        WX_TERMINAL_ADMIN => crate::shell::elevate::terminal(),
        WX_TASKMGR => {
            aether_shell_core::programs::apps::launch_taskmgr(None);
        }
        WX_SETTINGS => {
            winx_open("ms-settings:", None);
        }
        WX_EXPLORER => {
            // Like Win+E: aetherfiles when it is there. Starting explorer.exe directly could bring up Explorer's
            // shell in shell mode.
            crate::shell::open::open_folder_window("");
        }
        WX_SEARCH => {
            // Like Win+S. SAFETY: PostMessageW to the shell's window with a plain integer in WPARAM.
            let _ = unsafe {
                PostMessageW(
                    Some(MSG.get()),
                    WM_WINKEY,
                    WPARAM(W12_STARTKEY_SEARCH as usize),
                    LPARAM(0),
                )
            };
        }
        WX_RUN => crate::shell::shell_key::shell_key(b'R' as i32),
        WX_DESKTOP => crate::shell::shell_key::show_desktop_toggle(),
        WX_SWITCH => aether_shell_core::takeover::to_windows::ask(),
        _ => {}
    }
}

/// The left and top edges of the visible Start button's pill, or the bottom left corner of the work area without one.
fn winx_anchor() -> POINT {
    {
        let n = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        for it in items.iter().take(n) {
            if it.ty == IT_START && it.pill >= 0 && it.pill < NBOTTOM {
                if let Some(pl) = pills.get(it.pill as usize) {
                    if pl.shown {
                        let side = crate::features::bar_place::side_of(it.pill);
                        if side != 0 {
                            let r = crate::features::bar_place::item_rect(it, pl);
                            return POINT { x: if side == 1 { r.right } else { r.left }, y: r.bottom };
                        }
                        return POINT {
                            x: pl.x + it.x as i32,
                            y: if crate::features::bar_place::edge_of(it.pill) == 1 { pl.y + pl.ht } else { pl.y },
                        };
                    }
                }
            }
        }
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives during the call (SPI_GETWORKAREA fills it).
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    POINT { x: work.left, y: if crate::features::bar_place::bar_on_top() { work.top } else { work.bottom } }
}

/// The owner of the Win+X menu: the pill of the Start button when it is visible, otherwise `MSG`. `MSG` is never
/// shown, so SetForegroundWindow on it fails. snap.rs uses this too.
pub fn start_button() -> HWND {
    {
        let n = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        for it in items.iter().take(n) {
            if it.ty == IT_START && it.pill >= 0 && it.pill < NBOTTOM {
                if let Some(pl) = pills.get(it.pill as usize) {
                    if pl.shown && !pl.h.0.is_null() {
                        return pl.h;
                    }
                }
            }
        }
    }
    MSG.get()
}

/// Adds a text item to a menu.
fn winx_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let w = to_wide_z(text);
    // SAFETY: menu is a valid menu; w lives during the call.
    let _ = unsafe { crate::lang::AppendMenuW(menu, flags, id, pcw(&w)) };
}

/// Adds a separator to a menu.
fn winx_sep(menu: HMENU) {
    // SAFETY: menu is a valid menu from CreatePopupMenu.
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
}

/// `owner`: the clicked window (right click on Start), or None for Win+X (uses `start_button`).
pub fn menu(owner: Option<HWND>) {
    crate::features::desktop::menu::desk_menu_close();
    let owner = owner.unwrap_or_else(start_button);
    // SAFETY: m and pw are made here; m is destroyed below (and pw with it).
    let m = match unsafe { CreatePopupMenu() } {
        Ok(h) => h,
        Err(_) => return,
    };
    let pw = match unsafe { CreatePopupMenu() } {
        Ok(h) => h,
        Err(_) => {
            // SAFETY: m is a new menu that isn't used yet.
            let _ = unsafe { DestroyMenu(m) };
            return;
        }
    };
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 4) as usize, "Sign out");
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 1) as usize, "Sleep");
    if aether_core::pe_info::update_reboot_ready() {
        winx_item(pw, MF_STRING, (WX_PWR_BASE + 5) as usize, "Update and restart");
        winx_item(pw, MF_STRING, (WX_PWR_BASE + 6) as usize, "Update and shut down");
    }
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 2) as usize, "Restart");
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 3) as usize, "Shut down");
    winx_item(m, MF_STRING, WX_APPS as usize, "Installed apps");
    winx_item(m, MF_STRING, WX_POWER_OPTS as usize, "Power Options");
    winx_item(m, MF_STRING, WX_EVENTS as usize, "Event Viewer");
    winx_item(m, MF_STRING, WX_SYSTEM as usize, "System");
    winx_item(m, MF_STRING, WX_DEVMGR as usize, "Device Manager");
    winx_item(m, MF_STRING, WX_NETWORK as usize, "Network Connections");
    winx_item(m, MF_STRING, WX_DISK as usize, "Disk Management");
    winx_item(m, MF_STRING, WX_COMPMGMT as usize, "Computer Management");
    winx_sep(m);
    winx_item(m, MF_STRING, WX_TERMINAL as usize, "Terminal");
    winx_item(m, MF_STRING, WX_TERMINAL_ADMIN as usize, "Terminal (Admin)");
    winx_sep(m);
    winx_item(m, MF_STRING, WX_TASKMGR as usize, "Task Manager");
    winx_item(m, MF_STRING, WX_SETTINGS as usize, "Settings");
    winx_item(m, MF_STRING, WX_EXPLORER as usize, "File Explorer");
    winx_item(m, MF_STRING, WX_SEARCH as usize, "Search");
    winx_item(m, MF_STRING, WX_RUN as usize, "Run");
    winx_sep(m);
    // MF_POPUP: the id holds the handle of the power submenu.
    winx_item(m, MF_POPUP, pw.0 as usize, "Shut down or sign out");
    if aether_shell_core::takeover::to_windows::possible() {
        winx_item(m, MF_STRING, WX_SWITCH as usize, "Switch to Windows");
    }
    winx_item(m, MF_STRING, WX_DESKTOP as usize, "Desktop");
    let cmd = crate::shell::menu::track_menu(m, owner, winx_anchor(), false);
    // SAFETY: m is still a valid menu; destroyed once, here.
    let _ = unsafe { DestroyMenu(m) };
    winx_run(cmd);
}
