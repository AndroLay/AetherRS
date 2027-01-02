//! The menus of the taskbar and of a program on it.

use crate::shell::program_icon;
use crate::features::switcher::desktops::{vd_count, vd_everywhere, vd_set_everywhere};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use aether_shell_rt::bar::{MODE_CLASSIC, MODE_DOCK, MODE_SEGMENTED};
use aether_shell_rt::drawing::{RT, TF_GLYPH_MD, glyph, rgba};
use aether_shell_rt::paths::copy_wide;
use aether_shell_rt::prefs::{MODE, SEARCH, SMALL, TRAY_CLOCK, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, App, reload_icons, save_apps};
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::settings::save_settings;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::win::{s, sync_popup_menu_theme};
use aether_shell_rt::window_identity::property_store_aumid;

// ---------------------------------------------------------------- menu commands
const CMD_SMALL: i32 = 100;
const CMD_SEARCH: i32 = 101;
const CMD_TRAYCLOCK: i32 = 102;
const CMD_SEGMENTED: i32 = 103;
const CMD_DOCK: i32 = 104;
const CMD_CLASSIC: i32 = 105;
const CMD_TASKMGR: i32 = 106;
const CMD_TBSETTINGS: i32 = 107;
const CMD_SWITCH: i32 = 110;
const CMD_SPLIT: i32 = 119;
const CMD_APP_OPEN: i32 = 200;
const CMD_APP_PIN: i32 = 201;
const CMD_APP_CLOSE: i32 = 202;
const CMD_APP_SPIN: i32 = 203;
const CMD_APP_GROUP: i32 = 204;
const CMD_APP_ADMIN: i32 = 205;
const CMD_APP_LOC: i32 = 206;
const CMD_APP_RULE: i32 = 207;
const CMD_APP_TOP: i32 = 208;
const CMD_APP_DESKS: i32 = 218;
const CMD_APP_WINDOWS: i32 = 219;
const CMD_APP_ICON: i32 = 220;
const CMD_APP_ICON_BACK: i32 = 221;
const CMD_WIN0: i32 = 300;
const CMD_RECENT0: i32 = 400;
const CMD_TASK0: i32 = 450;
/// Workspaces, and the page they are arranged on.
const CMD_SPACE0: i32 = 620;
const CMD_SPACES: i32 = 640;

// ---------------------------------------------------------------- state
/// Bitmaps of the menu icons. This module owns them; `menu_icons` frees them.
static MENU_BMP: SyncCell<RefCell<[HBITMAP; 6]>> =
    SyncCell::new(RefCell::new([HBITMAP(std::ptr::null_mut()); 6]));

// ---------------------------------------------------------------- menu icons (Segoe MDL2 glyphs)
/// Render a crisp 32-bit 16x16 Fluent glyph bitmap using the active theme's ink color (or explicit color).
fn glyph_bitmap_colored(g: u16, color: D2D1_COLOR_F) -> HBITMAP {
    let sz = s(16.0);
    let mut bi: BITMAPINFO = unsafe { zeroed() };
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = sz;
    bi.bmiHeader.biHeight = -sz; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hb = match unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(h) if !h.0.is_null() => h,
        _ => return HBITMAP(std::ptr::null_mut()),
    };
    let dc = unsafe { CreateCompatibleDC(None) };
    let old = unsafe { SelectObject(dc, HGDIOBJ(hb.0)) };
    let rect = RECT { left: 0, top: 0, right: sz, bottom: sz };
    let rt = RT.borrow().as_ref().cloned();
    if let Some(rt) = rt {
        if unsafe { rt.BindDC(dc, &rect) }.is_ok() {
            unsafe {
                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            }
            let f = sz as f32;
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), f / 2.0, f / 2.0, f, color, 1.0);
            let _ = unsafe { rt.EndDraw(None, None) };
        }
    }
    unsafe {
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
    }
    hb
}

/// A 32-bit bitmap of 16x16 with one glyph, in the color of the dark or light theme.
fn glyph_bitmap(g: u16) -> HBITMAP {
    let ink = if LIGHT.get() {
        rgba(32, 32, 32, 1.0)
    } else {
        rgba(238, 241, 248, 1.0)
    };
    glyph_bitmap_colored(g, ink)
}

/// Replaces the `MENU_BMP` bitmaps with new glyphs (the old ones are deleted).
pub fn menu_icons() {
    sync_popup_menu_theme(!LIGHT.get());
    const GL: [u16; 6] = [0xE8A9, 0xE721, 0xE7F4, 0xE9D9, 0xE713, 0xE7E8];
    let mut bmp = MENU_BMP.borrow_mut();
    for (i, g) in GL.iter().enumerate() {
        if !bmp[i].0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(bmp[i].0)) };
        }
        bmp[i] = glyph_bitmap(*g);
    }
}

/// Puts a bitmap on a menu item (the result doesn't matter).
fn set_item_bitmap(m: HMENU, id: u32, by_pos: bool, hb: HBITMAP) {
    let mut mi: MENUITEMINFOW = unsafe { zeroed() };
    mi.cbSize = size_of::<MENUITEMINFOW>() as u32;
    mi.fMask = MIIM_BITMAP;
    mi.hbmpItem = hb;
    let _ = unsafe { SetMenuItemInfoW(m, id, by_pos, &mi) };
}

// ---------------------------------------------------------------- main menu (right click)
/// Joins menu flags: `base`, with `extra` when `on`.
fn menu_flags(base: MENU_ITEM_FLAGS, extra: MENU_ITEM_FLAGS, on: bool) -> MENU_ITEM_FLAGS {
    if on {
        MENU_ITEM_FLAGS(base.0 | extra.0)
    } else {
        base
    }
}

/// "Workspace" with all of them, once there are some.
fn append_spaces(m: HMENU) -> Vec<String> {
    let all = crate::features::personal::workspaces::workspace_names();
    if all.is_empty() {
        return all;
    }
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else { return Vec::new() };
    let here_raw = ini_string("shell", "workspace", "", 128);
    let here = (!here_raw.is_empty()
        && crate::log::exe_dir()
            .join("workspaces")
            .join(format!("{here_raw}.aethertheme"))
            .is_file())
    .then_some(here_raw);
    for (i, n) in all.iter().enumerate() {
        let name = crate::wide::to_wide_z(&n.replace('&', "&&"));
        let raw = crate::lang::raw(); // names stay as they were written
        let _ = unsafe { crate::lang::AppendMenuW(sub, menu_flags(MF_STRING, MF_CHECKED, here.as_ref() == Some(n)), (CMD_SPACE0 + i as i32) as usize, pcw(&name)) };
        drop(raw);
    }
    let _ = unsafe { crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null()) };
    append_text(sub, MF_STRING, CMD_SPACES, "Arrange workspaces");
    // SAFETY: the menu takes the submenu over and destroys it with itself.
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Workspace")) };
    all
}

/// AetherRS's main menu (right click on the taskbar or desktop).
pub fn main_menu(owner: HWND, pt: POINT, from_top: bool) {
    let (Ok(m), Ok(sub)) = (unsafe { CreatePopupMenu() }, unsafe { CreatePopupMenu() }) else {
        return;
    };
    let mode = MODE.get();
    // First, and the same for dock, bar, and top bar.
    if !crate::shell::widgets::wg_is_edit_mode() {
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, crate::shell::widgets::CMD_DESK_BAR as usize, w!("Edit the taskbar")) };
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == MODE_SEGMENTED),
            CMD_SEGMENTED as usize,
            w!("Segmented"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(sub, menu_flags(MF_STRING, MF_CHECKED, mode == MODE_DOCK), CMD_DOCK as usize, w!("Dock"))
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == MODE_CLASSIC),
            CMD_CLASSIC as usize,
            w!("Classic"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == aether_shell_rt::bar::MODE_SPLIT),
            CMD_SPLIT as usize,
            w!("Top bar and dock"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, SMALL.get()),
            CMD_SMALL as usize,
            w!("Small taskbar buttons"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(m, menu_flags(MF_STRING, MF_CHECKED, SEARCH.get()), CMD_SEARCH as usize, w!("Search"))
    };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Taskbar modes")) };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, TRAY_CLOCK.get()),
            CMD_TRAYCLOCK as usize,
            w!("Clock on taskbar"),
        )
    };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let editing_wg = crate::shell::widgets::wg_is_edit_mode();
    let edit_lbl = if editing_wg { w!("Done editing") } else { w!("Edit desktop") };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, editing_wg),
            crate::shell::widgets::WG_DESK_CMD_BASE as usize + 2, // CMD_DESK_LOCK -> wg_toggle_edit_mode
            edit_lbl,
        )
    };
    crate::shell::widgets::wg_append_desktop_menu(m);
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let spaces = append_spaces(m);
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TASKMGR as usize, w!("Task Manager")) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TBSETTINGS as usize, w!("AetherRS (Home & Settings)")) };
    if aether_shell_core::takeover::to_windows::possible() {
        append_text(m, MF_STRING, CMD_SWITCH, "Switch to Windows");
    }
    let mb = *MENU_BMP.borrow();
    set_item_bitmap(m, CMD_SMALL as u32, false, mb[0]);
    set_item_bitmap(m, CMD_SEARCH as u32, false, mb[1]);
    set_item_bitmap(m, 2, true, mb[2]);
    set_item_bitmap(m, CMD_TASKMGR as u32, false, mb[3]);
    set_item_bitmap(m, CMD_TBSETTINGS as u32, false, mb[4]);
    let cmd = crate::shell::menu::track_menu(m, owner, pt, from_top);
    let _ = unsafe { DestroyMenu(m) };
    if crate::shell::widgets::wg_handle_desktop_cmd(cmd) {
        return;
    }
    match cmd {
        CMD_SMALL => {
            SMALL.set(!SMALL.get());
            save_settings();
            reload_icons();
            super::place::relayout();
            super::room::app_bar_set_pos();
        }
        CMD_SEARCH => {
            SEARCH.set(!SEARCH.get());
            save_settings();
            super::place::relayout();
        }
        CMD_TRAYCLOCK => {
            TRAY_CLOCK.set(!TRAY_CLOCK.get());
            save_settings();
            super::place::relayout();
        }
        CMD_SEGMENTED => crate::shell::settings_reload::set_mode(MODE_SEGMENTED),
        CMD_DOCK => crate::shell::settings_reload::set_mode(MODE_DOCK),
        CMD_CLASSIC => crate::shell::settings_reload::set_mode(MODE_CLASSIC),
        CMD_SPLIT => crate::shell::settings_reload::set_mode(aether_shell_rt::bar::MODE_SPLIT),
        CMD_TASKMGR => {
            aether_shell_core::programs::apps::launch_taskmgr(None);
        }
        CMD_TBSETTINGS => crate::shell::open::open_aether_settings(Some("--page=home")),
        CMD_SWITCH => aether_shell_core::takeover::to_windows::ask(),
        CMD_SPACES => crate::shell::open::open_aether_settings(Some("--page=workspaces")),
        c if (CMD_SPACE0..CMD_SPACES).contains(&c) => {
            if let Some(n) = spaces.get((c - CMD_SPACE0) as usize) {
                crate::features::personal::workspaces::switch_workspace_async(Some(n));
            }
        }
        _ => {}
    }
}

/// Adds a menu item with text made at run time. AppendMenuW copies the string.
fn append_text(m: HMENU, flags: MENU_ITEM_FLAGS, id: i32, text: &str) {
    let wt = to_wide_z(text);
    // SAFETY: wt ends with a NUL and lives during the call.
    let _ = unsafe { crate::lang::AppendMenuW(m, flags, id as usize, pcw(&wt)) };
}

/// The right-click menu of a program on the bar (windows, "Recent" jump list, pin, close).
pub fn app_menu(owner: HWND, pt: POINT, ai: i32) {
    // A copy of the app: APPS can change while the menu is open. App has no Clone, so its fields are copied.
    let snap = {
        let apps = APPS.borrow();
        let Some(a) = usize::try_from(ai).ok().and_then(|i| apps.get(i)) else {
            return;
        };
        App {
            aumid: a.aumid.clone(),
            exe: a.exe.clone(),
            launch: a.launch.clone(),
            icon_name: a.icon_name.clone(),
            name: a.name.clone(),
            pin: a.pin,
            spin: a.spin,
            wins: a.wins.clone(),
            fg: a.fg,
            flash: a.flash,
            ..Default::default()
        }
    };
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let nwin = snap.wins.len();
    let nw = nwin.min(12);
    for (i, &hw) in snap.wins.iter().take(nw).enumerate() {
        // Titles longer than 60 characters are cut to 57 + "..."; an empty title uses the app's name.
        let mut buf = [0u16; 90];
        // SAFETY: buf lives during the call; hw is a window we know.
        let n = unsafe { GetWindowTextW(hw, &mut buf) }.clamp(0, 89) as usize;
        let mut t: Vec<u16> = buf[..n].to_vec();
        if t.len() > 60 {
            let cut = if (0xD800..=0xDBFF).contains(&t[56]) { 56 } else { 57 };
            t.truncate(cut);
            t.extend("...".encode_utf16());
        }
        let caption = String::from_utf16_lossy(&t);
        let label = if caption.is_empty() { snap.name.as_str() } else { caption.as_str() };
        append_text(m, MF_STRING, CMD_WIN0 + i as i32, label);
    }
    if nw > 0 {
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    // "Recent" jump list: the app's AUMID, or that of its first window. Without an AUMID this part is skipped.
    let mut aumid = snap.aumid.clone();
    if aumid.is_empty() && nw > 0 {
        // SAFETY: the app's first window, which we know.
        if let Ok(ps) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(snap.wins[0]) } {
            aumid = copy_wide(&property_store_aumid(&ps), 256);
        }
    }
    super::jump_list::jump_list_load(&aumid);
    let jl: Vec<String> = super::jump_list::JL_NAMES.borrow().iter().cloned().collect();
    let jl_n = jl.len();
    if jl_n > 0 {
        // SAFETY: a wide literal; a gray item (MF_GRAYED) without a command.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING | MF_GRAYED, 0, w!("Recent")) };
        for (i, name) in jl.iter().enumerate() {
            // '&' is doubled, so that it doesn't mark a menu letter; at most 598 characters.
            let mut t: Vec<u16> = Vec::new();
            for u in name.encode_utf16() {
                if t.len() >= 598 {
                    break;
                }
                if u == u16::from(b'&') {
                    t.push(u);
                }
                t.push(u);
            }
            t.push(0);
            // SAFETY: t ends with a NUL and lives during the call.
            let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, (CMD_RECENT0 + i as i32) as usize, pcw(&t)) };
        }
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    let mut tasks = super::jump_tasks::of(&aumid);
    let ident = if snap.aumid.is_empty() { snap.launch.clone() } else { snap.aumid.clone() };
    let packaged = snap.aumid.contains('!');
    let can_admin = if packaged { crate::shell::elevate::packaged_program(&snap.aumid).is_some() } else { !snap.exe.is_empty() };
    if can_admin {
        tasks = super::jump_tasks::without_own_admin(tasks, &snap.exe);
    }
    if !snap.launch.is_empty() {
        let title = if snap.name.is_empty() { "Open" } else { snap.name.as_str() };
        append_text(m, MF_STRING, CMD_APP_OPEN, title);
        for (i, t) in tasks.iter().enumerate() {
            let _own = crate::lang::raw();
            append_text(m, MF_STRING, CMD_TASK0 + i as i32, &t.name.replace('&', "&&"));
        }
        if can_admin {
            append_text(m, MF_STRING, CMD_APP_ADMIN, "Run as administrator");
        }
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    if !snap.launch.is_empty() || snap.pin >= 0 {
        let label = if snap.pin >= 0 { "Unpin from taskbar" } else { "Pin to taskbar" };
        append_text(m, MF_STRING, CMD_APP_PIN, label);
    }
    if !ident.is_empty() {
        let label = if snap.spin > 0 { "Unpin from Start" } else { "Pin to Start" };
        append_text(m, MF_STRING, CMD_APP_SPIN, label);
    }
    if MODE.get() == MODE_SEGMENTED && snap.pin >= 0 {
        let label = if snap.pin == 0 { "Move to right group" } else { "Move to left group" };
        append_text(m, MF_STRING, CMD_APP_GROUP, label);
    }
    if !snap.exe.is_empty() {
        append_text(m, MF_STRING, CMD_APP_LOC, "Open file location");
    }
    append_text(m, MF_STRING, CMD_APP_ICON, "Change icon...");
    if program_icon::chosen(&program_icon::names(&snap.aumid, &snap.exe)) {
        append_text(m, MF_STRING, CMD_APP_ICON_BACK, "Use the original icon");
    }
    let ours = crate::shell::open::explorer::windows_version(&snap.exe).is_some();
    if ours {
        append_text(m, MF_STRING, CMD_APP_WINDOWS, "Open the Windows version");
    } else if SHELL_MODE.get() && !snap.launch.is_empty() {
        append_text(m, MF_STRING, CMD_APP_WINDOWS, "Open with the Windows desktop");
    }
    let ruled = crate::features::snap::rules::rule_of(&snap.exe).is_some();
    if !snap.exe.is_empty() && (nwin > 0 || ruled) {
        append_text(m, menu_flags(MF_STRING, MF_CHECKED, ruled), CMD_APP_RULE, "Always open like this");
    }
    let top = !snap.wins.is_empty() && snap.wins.iter().all(|w| crate::features::personal::is_on_top(*w));
    let everywhere = nwin > 0 && snap.wins.iter().all(|w| vd_everywhere(*w));
    let desks = SHELL_MODE.get() && (everywhere || vd_count() > 1);
    if nwin > 0 {
        append_text(m, menu_flags(MF_STRING, MF_CHECKED, top), CMD_APP_TOP, "Always on top");
        if desks {
            append_text(m, menu_flags(MF_STRING, MF_CHECKED, everywhere), CMD_APP_DESKS, "Show on all desktops");
        }
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        let label = if nwin > 1 { "Close all windows" } else { "Close window" };
        append_text(m, MF_STRING, CMD_APP_CLOSE, label);
    }
    // A dock is nearly all icons: without this there was hardly a place to right-click for it.
    if !crate::shell::widgets::wg_is_edit_mode() {
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        append_text(m, MF_STRING, crate::shell::widgets::CMD_DESK_BAR, "Edit the taskbar");
    }
    let cmd = crate::shell::menu::track_menu(m, owner, pt, false);
    // SAFETY: m was made by CreatePopupMenu above and not destroyed yet.
    let _ = unsafe { DestroyMenu(m) };
    if crate::shell::widgets::wg_handle_desktop_cmd(cmd) {
        return;
    }
    if cmd >= CMD_RECENT0 && cmd < CMD_RECENT0 + jl_n as i32 {
        let item = super::jump_list::JL_ITEMS.borrow().get((cmd - CMD_RECENT0) as usize).cloned();
        if let Some(item) = item {
            super::jump_list::jump_list_open(owner, &item);
        }
    } else if cmd >= CMD_WIN0 && cmd < CMD_WIN0 + nw as i32 {
        let hw = snap.wins[(cmd - CMD_WIN0) as usize];
        // SAFETY: IsWindow is safe for any handle.
        if unsafe { IsWindow(Some(hw)) }.as_bool() {
            crate::shell::other_windows::activate_window(hw);
        }
    } else if let Some(t) = usize::try_from(cmd - CMD_TASK0).ok().and_then(|i| tasks.get(i)) {
        super::jump_tasks::run(t);
    } else if cmd == CMD_APP_OPEN {
        crate::shell::open::launch_app(&snap.launch);
    } else if cmd == CMD_APP_CLOSE {
        for &hw in &snap.wins {
            crate::shell::other_windows::close_by_menu(hw);
        }
    } else if cmd == CMD_APP_RULE {
        let on = crate::features::snap::rules::rule_toggle(&snap.exe, snap.wins.first().copied().unwrap_or_default());
        crate::shell::toast::hk_toast(if on { "This app now always opens in this place" } else { "This app opens where it likes again" }, 0xE73F);
    } else if cmd == CMD_APP_TOP {
        crate::features::personal::set_on_top(&snap.wins, !top);
    } else if cmd == CMD_APP_DESKS {
        let done = snap.wins.iter().filter(|w| vd_set_everywhere(**w, !everywhere)).count();
        if done < snap.wins.len() {
            crate::shell::toast::hk_toast("Windows doesn't allow this for a program that runs as administrator", 0xE783);
        }
    } else if cmd == CMD_APP_WINDOWS {
        if ours {
            crate::shell::open::explorer::open_windows_version(&snap.exe);
        } else {
            let t = if packaged { format!("shell:AppsFolder\\{}", snap.aumid) } else { snap.exe.clone() };
            crate::shell::open::explorer::hk_temp_explorer(t);
        }
    } else if cmd == CMD_APP_PIN {
        super::pins::toggle_pin(&snap);
    } else if cmd == CMD_APP_SPIN {
        super::pins::start_pin_toggle_ident(&ident);
    } else if cmd == CMD_APP_GROUP {
        if let Some(i) = super::pins::app_index_by_identity(&snap) {
            {
                let mut apps = APPS.borrow_mut();
                if apps[i].pin >= 0 {
                    apps[i].pin = 1 - apps[i].pin.min(1);
                }
            }
            save_apps();
            super::place::relayout();
        }
    } else if cmd == CMD_APP_ADMIN {
        if packaged {
            crate::shell::elevate::packaged(&snap.aumid, &snap.name);
        } else {
            crate::shell::elevate::file(&snap.exe, "");
        }
    } else if cmd == CMD_APP_ICON {
        program_icon::choose(&program_icon::names(&snap.aumid, &snap.exe));
    } else if cmd == CMD_APP_ICON_BACK {
        program_icon::forget(&program_icon::names(&snap.aumid, &snap.exe));
    } else if cmd == CMD_APP_LOC {
        if let Some((dir, _)) = snap.exe.rsplit_once('\\') {
            crate::shell::open::open_folder_window(dir);
        }
    }
    super::jump_list::jump_list_free();
}
