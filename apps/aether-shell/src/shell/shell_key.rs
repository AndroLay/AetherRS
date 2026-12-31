//! Shortcuts with the Win key: what each of them does (`hotkeys` receives them).

use std::ffi::c_void;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::core::PCSTR;
use aether_shell_rt::bar::{ITEMS, IT_APP, IT_VOL, MARGIN_B, NBOTTOM, NITEMS, PILLS, PN_CAL, PN_QS};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::DESK;
use aether_shell_rt::win::{HI, s};
use aether_shell_rt::window_identity::is_task_window;
use crate::dock_logic::{W12DK_LAUNCH, W12DK_MINIMIZE, w12_dock_pick};
use crate::features::panel::panel_toggle;

/// Windows minimized by `desk_minimize_all` (at most 64).
static SD_WINS: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Brings back the windows minimized by Win+D/Win+M/Win+Home, from the lowest up, so that their order is the same as
/// before. `false` when there is nothing to bring back.
pub fn desk_restore_all() -> bool {
    let wins: Vec<HWND> = SD_WINS.borrow().to_vec();
    let iconic = |w: HWND| unsafe { IsWindow(Some(w)).as_bool() && IsIconic(w).as_bool() };
    let any = wins.iter().any(|&w| iconic(w));
    if any {
        for &w in wins.iter().rev() {
            if iconic(w) {
                // SAFETY: w was checked with IsWindow and IsIconic above.
                let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
            }
        }
    }
    SD_WINS.borrow_mut().clear();
    any
}

/// Minimizes every program window except `keep` (Win+Home). Administrator windows can't be minimized by a normal
/// process (UIPI) and stay visible.
pub fn desk_minimize_all(keep: Option<HWND>) {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: GetTopWindow and GetWindow only read the order of windows.
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() && found.len() < 64 {
        let visible_app = unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() };
        if Some(w) != keep && is_task_window(w) && visible_app {
            found.push(w);
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    for &h in &found {
        // SAFETY: h is a window that was just enumerated.
        let _ = unsafe { ShowWindowAsync(h, SW_SHOWMINNOACTIVE) };
    }
    *SD_WINS.borrow_mut() = found;
    match keep {
        Some(k) => crate::shell::other_windows::activate_window(k),
        None => {
            let desk = DESK.get();
            if !desk.0.is_null() {
                // SAFETY: desk is our own window.
                let _ = unsafe { SetForegroundWindow(desk) };
            }
        }
    }
}

/// The Windows Run dialog (shell32 ordinal 61), modal on its own thread, activated in the foreground.
unsafe extern "system" fn run_dlg_thread(_arg: *mut c_void) -> u32 {
    type RunFileDlg = unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32);
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX) };
    let mut launched = false;
    if let Ok(sh) = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(w!("shell32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(sh, PCSTR(61usize as *const u8)) } {
            // SAFETY: function 61 of shell32, RunFileDlg, with the same type since Windows 95.
            let run: RunFileDlg = unsafe { std::mem::transmute(f) };
            // A hidden owner in the foreground, so that the Run dialog always appears in front and takes the typing.
            let owner = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(HI.get()),
                    None,
                )
                .unwrap_or_default()
            };
            if !owner.0.is_null() {
                let _ = unsafe { SetForegroundWindow(owner) };
            }
            unsafe { run(owner, HICON::default(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), 0) };
            if !owner.0.is_null() {
                let _ = unsafe { DestroyWindow(owner) };
            }
            launched = true;
        }
    }
    if !launched {
        let _ = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                w!("shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}"),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
    }
    unsafe { CoUninitialize() };
    0
}

/// Opens Quick Settings above the bar's volume icon, or in the bottom right corner when there is none.
pub fn shell_open_qs() {
    let nitems = NITEMS.get().max(0) as usize;
    let anchor = {
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        let found = items.iter().take(nitems).find_map(|it| {
            if it.ty != IT_VOL || it.pill < 0 || it.pill >= NBOTTOM {
                return None;
            }
            let p = pills.get(it.pill as usize)?;
            if !p.shown {
                return None;
            }
            crate::features::bar_place::opens_from(Some(crate::features::bar_place::edge_of(it.pill)));
            Some(crate::features::bar_place::item_anchor(it, p))
        });
        found
    };
    if let Some((ax, ay)) = anchor {
        panel_toggle(PN_QS, ax, ay);
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives during the call.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    panel_toggle(PN_QS, work.right - s(200.0), work.bottom);
}

/// Win+1..9 opens the nth program on the dock (in the order of the IT_APP items). `w12_dock_pick` decides between
/// focus, minimize and start.
fn dock_number(n: i32) {
    let nitems = NITEMS.get().max(0) as usize;
    let ai = {
        let items = ITEMS.borrow();
        let mut seen = 0;
        let mut found = None;
        for it in items.iter().take(nitems) {
            if it.ty != IT_APP {
                continue;
            }
            seen += 1;
            if seen == n {
                found = Some(it.app);
                break;
            }
        }
        found
    };
    let Some(ai) = ai else {
        return;
    };
    let Ok(idx) = usize::try_from(ai) else {
        return;
    };
    // Copy the program's windows, so that APPS isn't borrowed while calling other functions.
    let wins: Vec<HWND> = match APPS.borrow().get(idx) {
        Some(a) => a.wins.clone(),
        None => return,
    };
    // SAFETY: GetForegroundWindow has no parameters.
    let fg = unsafe { GetForegroundWindow() };
    // the last match counts, hence rposition.
    let cur = wins.iter().rposition(|&w| w == fg).map_or(-1, |p| p as i32);
    let pick = w12_dock_pick(wins.len() as i32, cur);
    if pick == W12DK_LAUNCH {
        // Without a window: the same as a click on the dock.
        crate::features::dock::clicks::click_app(ai, false);
        return;
    }
    crate::features::dock::clicks::quiet_start(1000);
    if pick == W12DK_MINIMIZE {
        if let Some(&first) = wins.first() {
            crate::shell::other_windows::minimize_dock_window(first);
        }
    } else if let Some(&w) = usize::try_from(pick).ok().and_then(|p| wins.get(p)) {
        crate::shell::other_windows::activate_window(w);
    }
}

/// Shortcuts with the Win key (without other modifiers).
pub fn shell_key(vk: i32) {
    shell_key_ex(vk, 0);
}

fn shell_open_qs_sub(sub: i32) {
    shell_open_qs();
    crate::features::panel::show_page(sub);
}

/// Shortcuts with the Win key (`mods`: bit0=Shift, bit1=Ctrl, bit2=Alt).
pub fn shell_key_ex(vk: i32, mods: u32) {
    crate::features::desktop::menu::desk_menu_close();
    if mods == 1 {
        // Win+Shift+<key>
        match vk {
            0x53 => crate::features::capture::area::shot_area_start(), // Win+Shift+S
            0x52 => crate::features::capture::area::shot_area_start_record(), // Win+Shift+R: record the screen
            0x4D => {
                // Win+Shift+M: bring minimized windows back
                for w in snap_visible_windows_for_restore() {
                    let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
                }
            }
            0x25 => crate::features::snap::place::snap_move_monitor(-1), // Win+Shift+Left
            0x27 => crate::features::snap::place::snap_move_monitor(1),  // Win+Shift+Right
            _ => {}
        }
        return;
    }
    if mods == 2 {
        // Win+Ctrl+<key>
        match vk {
            0x4C => {
                let _ = aether_shell_core::quick::access::toggle_live_captions();
            }
            0x43 => aether_shell_core::quick::access::acc_toggle_color_filter(),
            0x4F => {
                let _ = unsafe {
                    ShellExecuteW(None, w!("open"), w!("osk.exe"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
                };
            }
            _ => {}
        }
        return;
    }
    if mods == 4 {
        // Win+Alt+<key>
        match vk {
            0x54 => crate::features::snap::place::tile_all_windows(), // Win+Alt+T
            0x44 => {
                // Win+Alt+D: Calendar flyout
                let mon = crate::shell::monitors::target_monitor().monitor;
                panel_toggle(PN_CAL, mon.right - s(180.0), mon.bottom - crate::features::bar_place::bar_h() - s(MARGIN_B as f32));
            }
            _ => {}
        }
        return;
    }

    match vk {
        0x45 => crate::shell::open::open_folder_window(""), // Win+E
        0x52 => {
            // Win+R: always the Windows Run dialog (shell32 ordinal 61, or shell:::).
            let res = unsafe {
                windows::Win32::System::Threading::CreateThread(
                    None,
                    0,
                    Some(run_dlg_thread),
                    None,
                    windows::Win32::System::Threading::THREAD_CREATION_FLAGS(0),
                    None,
                )
            };
            if let Ok(t) = res {
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(t) };
            }
        }
        0x49 => crate::shell::open::shell_open("ms-settings:"), // Win+I
        0x44 => show_desktop_toggle(),      // Win+D
        0x4D => {
            // Win+M: minimize every window
            let mut list: Vec<HWND> = Vec::new();
            unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
                if is_task_window(w) && !unsafe { IsIconic(w).as_bool() } {
                    (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
                }
                BOOL(1)
            }
            unsafe {
                let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
            }
            for w in list {
                let _ = unsafe { ShowWindowAsync(w, SW_MINIMIZE) };
            }
        }
        0x41 => shell_open_qs(),            // Win+A: Quick Settings
        0x4E | 0x57 => {
            // Win+N / Win+W: open Aether Island / Notification Center
            crate::shell::notch::notch_hotkey();
        }
        0x58 => crate::features::winx::menu(None),            // Win+X
        0x56 => {
            crate::features::desktop::menu::desk_menu_close();
            crate::features::clipboard::toggle(); // Win+V
        }
        0xBE | 0xBA => {
            crate::features::desktop::menu::desk_menu_close();
            crate::features::emoji::emo_toggle(); // Win+. / Win+;
        }
        0x5A => {
            // Win+Z: Snap Layouts
            crate::features::desktop::menu::desk_menu_close();
            crate::features::snap::place::snap_layout_menu();
        }
        0x50 => shell_open_qs_sub(crate::features::quick_settings::pages::SUB_PROJECT), // Win+P: Project
        0x4B => shell_open_qs_sub(crate::features::quick_settings::pages::SUB_PROJECT),    // Win+K: Cast
        0x24 => {
            // Win+Home: minimize every window except the active one
            let fg = unsafe { GetForegroundWindow() };
            let mut list: Vec<HWND> = Vec::new();
            unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
                if is_task_window(w) && !unsafe { IsIconic(w).as_bool() } {
                    (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
                }
                BOOL(1)
            }
            unsafe {
                let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
            }
            for w in list {
                if w != fg {
                    let _ = unsafe { ShowWindowAsync(w, SW_MINIMIZE) };
                }
            }
        }
        0x13 => crate::shell::open::shell_open("ms-settings:about"), // Win+Pause: System Info
        0x2C => crate::features::capture::screen::hk_screenshot(), // Win+PrtScn: save the full screen
        0x53 => crate::features::capture::area::shot_area_start(),     // Win+Shift+S
        0x25 | 0x26 | 0x27 | 0x28 => crate::features::snap::place::snap_key(vk), // Win+Arrows
        0x31..=0x39 => dock_number(vk - 0x30),     // Win+1..9
        0x30 => dock_number(10),                   // Win+0: tenth app
        _ => {}
    }
}

fn snap_visible_windows_for_restore() -> Vec<HWND> {
    let mut list = Vec::new();
    unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
        if is_task_window(w) && unsafe { IsIconic(w).as_bool() } {
            (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
    }
    list
}

/// Some app window is visible and not minimized (using the same `is_task_window` filter).
fn desk_has_visible_app() -> bool {
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() {
        if is_task_window(w) && !unsafe { IsIconic(w) }.as_bool() {
            return true;
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    false
}

/// ShowDesktopToggle, changed: while some app is still visible (including ones opened after
/// a previous Win+D, e.g. Task Manager), minimize all of them and MERGE them into the restore list. Restore only
/// when no app is visible anymore. Before, one old window that was still minimized made the second press
/// always restore, and new windows were not minimized.
pub fn show_desktop_toggle() {
    if !desk_has_visible_app() && desk_restore_all() {
        return;
    }
    let earlier: Vec<HWND> = SD_WINS.borrow().to_vec();
    desk_minimize_all(None);
    let mut minimized = SD_WINS.borrow_mut();
    for h in earlier {
        if !minimized.contains(&h) && unsafe { IsWindow(Some(h)) }.as_bool() {
            minimized.push(h);
        }
    }
}
