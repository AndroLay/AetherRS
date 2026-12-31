//! What a click on an item does.

use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::{
    ITEMS, IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN, IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV,
    IT_NET, IT_NOTE, IT_SEARCH, IT_START, IT_TASKVIEW, IT_TCLOCK, IT_USB, IT_VOL, MODE_CLASSIC, NBOTTOM, NITEMS,
    NOTE_APP, PILLS, PN_BATT, PN_CAL, PN_QS, PN_START, PN_WIFI,
};
use aether_shell_rt::ids::T_QUIET;
use aether_shell_rt::media::{focus_media_source, media_cmd};
use aether_shell_rt::prefs::{ini_string, MODE};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::{QUIET, SHELL_MODE};
use aether_shell_rt::win::{s, send_keys, set_timer};
use crate::features::dock::state::{BOUNCE_KEY, BOUNCE_START};
use crate::features::panel::panel_toggle;

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// A quiet time after a dock action: hidden pills are not shown.
pub fn quiet_start(ms: u32) {
    QUIET.set(true);
    set_timer(T_QUIET, ms);
}

/// A click on a program's icon: start it with `new_instance` or without windows; with one window: minimize it when it
/// is active, otherwise focus it; with more: repeated clicks go through them.
pub fn click_app(ai: i32, new_instance: bool) {
    quiet_start(1000);
    // Copy the data first: APPS must not be borrowed while calling Win32, which can cause messages.
    let (launch, wins) = {
        let apps = APPS.borrow();
        let Some(a) = apps.get(ai as usize) else {
            return;
        };
        (a.launch.clone(), a.wins.clone())
    };
    if new_instance && !wins.is_empty() {
        let mode = ini_string("shell", "tb_midclick", "new", 16);
        if mode.eq_ignore_ascii_case("close") {
            crate::shell::other_windows::close(wins[0]);
            return;
        }
        if mode.eq_ignore_ascii_case("minimize") {
            crate::shell::other_windows::minimize_dock_window(wins[0]);
            return;
        }
    }
    if new_instance || wins.is_empty() {
        start_new(&launch);
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let cur = wins.iter().rposition(|&w| w == fg);
    if wins.len() == 1 {
        if cur == Some(0) {
            crate::shell::other_windows::minimize_dock_window(fg);
        } else {
            crate::log::timed("to front", || crate::shell::other_windows::activate_window(wins[0]));
        }
    } else {
        // repeated clicks = next window
        crate::log::timed("to front", || crate::shell::other_windows::activate_window(if cur.is_some() { wins[wins.len() - 1] } else { wins[0] }));
    }
}

/// Start it, with the bounce of its icon.
fn start_new(launch: &str) {
    crate::log::timed("start app", || crate::shell::open::launch_app(launch));
    let key: Vec<u16> = launch.encode_utf16().take(599).collect();
    *BOUNCE_KEY.borrow_mut() = String::from_utf16_lossy(&key);
    // SAFETY: GetTickCount64 takes nothing.
    BOUNCE_START.set(unsafe { GetTickCount64() });
    super::anim::start_anim();
}

/// A program of the taskbar once more, as administrator. One of which only the window is known just starts.
pub fn app_as_admin(ai: i32) {
    let Some((launch, exe, aumid, name)) =
        APPS.borrow().get(ai as usize).map(|a| (a.launch.clone(), a.exe.clone(), a.aumid.clone(), a.name.clone()))
    else {
        return;
    };
    quiet_start(1000);
    if aumid.contains('!') {
        crate::shell::elevate::packaged(&aumid, &name);
    } else if !exe.is_empty() {
        crate::shell::elevate::file(&exe, "");
    } else {
        start_new(&launch);
    }
}

/// A left click on a program. With Shift it starts once more, with Ctrl+Shift as administrator, as in Windows.
fn click_app_with_keys(ai: i32) {
    if !held(VK_SHIFT) {
        click_app(ai, false);
    } else if held(VK_CONTROL) {
        app_as_admin(ai);
    } else {
        let Some(launch) = APPS.borrow().get(ai as usize).map(|a| a.launch.clone()) else { return };
        quiet_start(1000);
        start_new(&launch);
    }
}

/// Whether a key is down, as of the mouse message being handled.
pub fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState takes any key.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

/// Shift + right click on a program: the menu of its window (Restore, Move, Size, Close), as in Windows. False when it
/// has no window.
pub fn window_menu(ai: i32, pt: POINT) -> bool {
    let wins = APPS.borrow().get(ai as usize).map(|a| a.wins.clone()).unwrap_or_default();
    // SAFETY: GetForegroundWindow takes nothing.
    let front = unsafe { GetForegroundWindow() };
    let Some(&w) = wins.iter().find(|&&w| w == front).or(wins.first()) else { return false };
    quiet_start(1000);
    crate::shell::other_windows::system_menu(w, pt);
    true
}

/// A click on the last bit of a taskbar that goes from edge to edge: show the desktop, or bring the windows back. Follows
/// Windows' own switch for it. `at` is the place along the bar.
pub fn click_at_end(pi: i32, at: i32) {
    let full = MODE.get() == MODE_CLASSIC && pi == 0 && SHELL_MODE.get();
    if !full || crate::shell::widgets::wg_is_edit_mode() {
        return;
    }
    let Some(p) = PILLS.borrow().first().copied() else { return };
    let len = if crate::features::bar_place::side_of(pi) != 0 { p.ht } else { p.w };
    const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    if at >= len - s(12.0) && aether_core::reg::get_dword(ADVANCED, "TaskbarSd") != Some(0) {
        super::tooltip::tip_hide();
        crate::shell::shell_key::show_desktop_toggle();
    }
}

/// What a dock item does; `middle` = middle click (another instance).
pub fn activate_item(idx: i32, middle: bool) {
    if idx < 0 || idx >= NITEMS.get() {
        return;
    }
    let it = match ITEMS.borrow().get(idx as usize) {
        Some(it) => *it,
        None => return,
    };
    let p = match PILLS.borrow().get(it.pill as usize) {
        Some(p) => *p,
        None => return,
    };
    // anchor: the middle of the item, at the pill's y
    let (ox, oy) = super::mirror::anchor_offset(); // clicked on the taskbar of another screen
    let (ax, ay) = crate::features::bar_place::item_anchor(&it, &p);
    let (ax, ay) = (ax + ox, ay + oy);
    crate::features::bar_place::opens_from(Some(crate::features::bar_place::edge_of(it.pill)));
    crate::log::timed(&format!("item {}", it.ty), || match it.ty {
        IT_APP if middle => click_app(it.app, true),
        IT_APP => click_app_with_keys(it.app),
        IT_NOTE => {
            quiet_start(1000);
            crate::shell::open::shell_open(NOTE_APP); // Notepad from the Store: DesktopAppxActivator works without Explorer
        }
        IT_SEARCH | IT_START => crate::log::timed("Start", || panel_toggle(PN_START, ax, ay)),
        IT_TASKVIEW => {
            if SHELL_MODE.get() {
                crate::features::switcher::taskview::tv_toggle();
            } else {
                quiet_start(1000);
                send_keys(VK_LWIN.0, VK_TAB.0, 0);
            }
        }
        IT_NET => panel_toggle(PN_WIFI, ax, ay),
        IT_VOL => panel_toggle(PN_QS, ax, ay),
        IT_BAT => panel_toggle(PN_BATT, ax, ay),
        IT_TCLOCK | IT_CLOCK | IT_BELL => {
            if SHELL_MODE.get() {
                panel_toggle(PN_CAL, ax, ay);
            } else {
                quiet_start(1000);
                send_keys(VK_LWIN.0, b'N' as u16, 0);
            }
        }
        IT_CHEV => crate::features::tray::toggle(ax, ay),
        aether_shell_rt::bar::IT_STAT | aether_shell_rt::bar::IT_WEATHER | aether_shell_rt::bar::IT_SPEED..=aether_shell_rt::bar::IT_TITLE => crate::shell::widgets::bar_widget_click(it.ty, ax, ay),
        aether_shell_rt::bar::IT_DESKS => crate::features::switcher::desktops::vd_clicked(crate::shell::widgets::bar_desks_hit(ax, ay)),
        IT_USB => crate::features::usb::menu(ax, ay),
        aether_shell_rt::bar::IT_PRINTER => crate::features::printers::menu(ax, ay, false),
        aether_shell_rt::bar::IT_KBD => crate::features::kbd::menu(ax, ay),
        IT_MEDIA_MAIN => focus_media_source(),
        IT_MEDIA_PREV => media_cmd(0, "dock"),
        IT_MEDIA_PLAY => media_cmd(1, "dock"),
        IT_MEDIA_NEXT => media_cmd(2, "dock"),
        _ => {}
    });
    crate::features::bar_place::opens_from(None); // only for what this click has opened
}

/// Fills `r` with the screen box of the dock icon of window `w`.
pub fn dock_icon_rect(w: HWND, r: &mut RECT) -> bool {
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let apps = APPS.borrow();
    for it in items.iter().take(n) {
        if it.ty != IT_APP || it.pill < 0 || it.pill >= NBOTTOM {
            continue;
        }
        let Some(p) = pills.get(it.pill as usize).copied() else {
            continue;
        };
        if !p.shown {
            continue;
        }
        let Some(a) = apps.get(it.app as usize) else {
            continue;
        };
        if a.wins.contains(&w) {
            *r = crate::features::bar_place::item_rect(it, &p);
            return true;
        }
    }
    false
}

/// the item in pill `pi` at client x, or -1.
pub fn hit_item(pi: i32, x: i32) -> i32 {
    let xf = x as f32;
    // Also for the magnified dock: the point under the pointer stays where it is (`dock_wave`).
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    for (i, it) in items.iter().enumerate().take(n) {
        if it.pill == pi && xf >= it.x && xf < it.x + it.w {
            return i as i32;
        }
    }
    -1
}
