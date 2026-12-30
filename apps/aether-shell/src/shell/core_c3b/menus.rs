// The menus of the taskbar and its programs, modes, and reloading the settings. Nothing here writes
// `Winlogon\Shell`; shell_mode_configured only reads it.

use aether_core::few::SortFew;
use super::prelude::*;
use super::hooks::arm_clock;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows::core::{BSTR, PCSTR};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::System::TaskScheduler::ITaskService;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, IApplicationDocumentLists, IShellItem, SHGetIDListFromObject,
    SHGetKnownFolderPath, ShellExecuteExW, ShellExecuteW, ADLT_RECENT, FOLDERID_Startup,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY,
};

// ---------------------------------------------------------------- menu commands
pub const CMD_SMALL: i32 = 100;
pub const CMD_SEARCH: i32 = 101;
pub const CMD_TRAYCLOCK: i32 = 102;
pub const CMD_SEGMENTED: i32 = 103;
pub const CMD_DOCK: i32 = 104;
pub const CMD_CLASSIC: i32 = 105;
pub const CMD_TASKMGR: i32 = 106;
pub const CMD_TBSETTINGS: i32 = 107;
pub const CMD_EXIT: i32 = 108;
pub const CMD_AUTOSTART: i32 = 109;
pub const CMD_SWITCH: i32 = 110;
pub const CMD_SPLIT: i32 = 119;
pub const CMD_APP_OPEN: i32 = 200;
pub const CMD_APP_PIN: i32 = 201;
pub const CMD_APP_CLOSE: i32 = 202;
pub const CMD_APP_SPIN: i32 = 203;
pub const CMD_APP_GROUP: i32 = 204;
pub const CMD_APP_ADMIN: i32 = 205;
pub const CMD_APP_LOC: i32 = 206;
pub const CMD_APP_RULE: i32 = 207;
pub const CMD_APP_TOP: i32 = 208;
const CMD_APP_WINDOWS: i32 = 219;
pub const CMD_WIN0: i32 = 300;
pub const CMD_RECENT0: i32 = 400;
const CMD_TASK0: i32 = 450;
/// Workspaces, and the page they are arranged on.
const CMD_SPACE0: i32 = 620;
const CMD_SPACES: i32 = 640;
pub const JL_MAX: u32 = 8;

// ---------------------------------------------------------------- state
/// Bitmaps of the menu icons. This module owns them; `menu_icons` frees them.
pub static MENU_BMP: SyncCell<RefCell<[HBITMAP; 6]>> =
    SyncCell::new(RefCell::new([HBITMAP(std::ptr::null_mut()); 6]));
/// Jump list items, in the same order as `JL_NAMES`.
pub static JL_ITEMS: SyncCell<RefCell<Vec<IShellItem>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static JL_NAMES: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));
/// The program window that was active last.
pub static LAST_APP: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// The DWM thumbnail of the animation, as isize (windows 0.61.3 has no HTHUMBNAIL).
pub static ANIM_THUMB: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
// ---------------------------------------------------------------- autostart (menu "Start with Windows")
// The truth is in aether-startup.ps1 (a Startup shortcut or the sign-in task "\AetherRS"). The shell only reads the
// state when the menu opens; it doesn't write it and runs no PowerShell.

// The shell can't change this: that would need PowerShell with aether-startup.ps1. The menu item is gray and only
// shows the state.

// `sync_popup_menu_theme` moved to `super::shell_gfx_base`.

// ---------------------------------------------------------------- menu icons (Segoe MDL2 glyphs)
/// Render a crisp 32-bit 16x16 Fluent glyph bitmap using the active theme's ink color (or explicit color).
pub fn glyph_bitmap_colored(g: u16, color: D2D1_COLOR_F) -> HBITMAP {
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
pub fn glyph_bitmap(g: u16) -> HBITMAP {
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
pub fn set_item_bitmap(m: HMENU, id: u32, by_pos: bool, hb: HBITMAP) {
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
    if !super::widgets::wg_is_edit_mode() {
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, super::widgets::CMD_DESK_BAR as usize, w!("Edit the taskbar")) };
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
            menu_flags(MF_STRING, MF_CHECKED, mode == super::state::MODE_SPLIT),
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
    let editing_wg = super::widgets::wg_is_edit_mode();
    let edit_lbl = if editing_wg { w!("Done editing") } else { w!("Edit desktop") };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, editing_wg),
            super::widgets::WG_DESK_CMD_BASE as usize + 2, // CMD_DESK_LOCK -> wg_toggle_edit_mode
            edit_lbl,
        )
    };
    super::widgets::wg_append_desktop_menu(m);
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let spaces = append_spaces(m);
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TASKMGR as usize, w!("Task Manager")) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TBSETTINGS as usize, w!("AetherRS (Home & Settings)")) };
    if crate::to_windows::possible() {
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
    if super::widgets::wg_handle_desktop_cmd(cmd) {
        return;
    }
    match cmd {
        CMD_SMALL => {
            SMALL.set(!SMALL.get());
            save_settings();
            reload_icons();
            relayout();
            app_bar_set_pos(); // pub(crate) di core_c3.rs:1566
        }
        CMD_SEARCH => {
            SEARCH.set(!SEARCH.get());
            save_settings();
            relayout();
        }
        CMD_TRAYCLOCK => {
            TRAY_CLOCK.set(!TRAY_CLOCK.get());
            save_settings();
            relayout();
        }
        CMD_SEGMENTED => crate::shell::settings_reload::set_mode(MODE_SEGMENTED),
        CMD_DOCK => crate::shell::settings_reload::set_mode(MODE_DOCK),
        CMD_CLASSIC => crate::shell::settings_reload::set_mode(MODE_CLASSIC),
        CMD_SPLIT => crate::shell::settings_reload::set_mode(super::state::MODE_SPLIT),
        CMD_TASKMGR => {
            crate::apps::launch_taskmgr(None);
        }
        CMD_TBSETTINGS => crate::shell::open::open_aether_settings(Some("--page=home")),
        CMD_SWITCH => crate::to_windows::ask(),
        CMD_SPACES => crate::shell::open::open_aether_settings(Some("--page=workspaces")),
        c if (CMD_SPACE0..CMD_SPACES).contains(&c) => {
            if let Some(n) = spaces.get((c - CMD_SPACE0) as usize) {
                crate::features::personal::workspaces::switch_workspace_async(Some(n));
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- jump list "Recent"
// Recent documents from ApplicationDocumentLists for a dock program's AUMID. Read when the right-click menu opens and
// released when it closes (jump_list_free at the end of app_menu).

/// Releases the jump list items (dropping an `IShellItem` releases its COM reference).
pub fn jump_list_free() {
    JL_ITEMS.borrow_mut().clear();
    JL_NAMES.borrow_mut().clear();
}

/// Loads up to `JL_MAX` recent documents of an AUMID. Empty without an AUMID or when COM fails.
pub fn jump_list_load(aumid: &str) {
    jump_list_free();
    if aumid.is_empty() {
        return;
    }
    let adl: IApplicationDocumentLists =
        match unsafe { CoCreateInstance(&ApplicationDocumentLists, None::<&IUnknown>, CLSCTX_INPROC_SERVER) } {
            Ok(v) => v,
            Err(_) => return,
        };
    let wid = to_wide_z(aumid);
    // SAFETY: wid ends with a NUL and lives during the call.
    if unsafe { adl.SetAppID(pcw(&wid)) }.is_err() {
        return;
    }
    let arr: IObjectArray = match unsafe { adl.GetList::<IObjectArray>(ADLT_RECENT, JL_MAX) } {
        Ok(v) => v,
        Err(_) => return,
    };
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    let mut items = JL_ITEMS.borrow_mut();
    let mut names = JL_NAMES.borrow_mut();
    for i in 0..n {
        if items.len() >= JL_MAX as usize {
            break;
        }
        let it: IShellItem = match unsafe { arr.GetAt::<IShellItem>(i) } {
            Ok(v) => v,
            Err(_) => continue,
        };
        // SAFETY: the COM string from GetDisplayName is freed with CoTaskMemFree below.
        let Ok(p) = (unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) }) else {
            continue;
        };
        if p.0.is_null() {
            continue;
        }
        // SAFETY: p.0 points to a string with NUL from COM.
        let title = unsafe { from_pcwstr(p.0 as *const u16) };
        names.push(copy_wide(&title, 260));
        // SAFETY: p.0 comes from GetDisplayName and hasn't been freed.
        unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
        items.push(it);
    }
}

/// Opens a recent document through the item's PIDL (`SEE_MASK_IDLIST`). The item stays in `JL_ITEMS`.
pub fn jump_list_open(owner: HWND, item: &IShellItem) {
    // SAFETY: item lives during the call; pidl is freed below with CoTaskMemFree.
    let pidl = match unsafe { SHGetIDListFromObject(item) } {
        Ok(p) if !p.is_null() => p,
        _ => return,
    };
    // SAFETY: SHELLEXECUTEINFOW is plain data; zero is a valid start.
    let mut sei: SHELLEXECUTEINFOW = unsafe { zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI;
    sei.hwnd = owner;
    sei.nShow = SW_SHOWNORMAL.0;
    sei.lpIDList = pidl as *mut c_void;
    // SAFETY: sei and pidl live during ShellExecuteExW.
    let opened = unsafe { ShellExecuteExW(&mut sei) };
    if let Err(e) = opened {
        // SAFETY: item lives during the call; the string is freed right after it is read.
        let name = unsafe {
            item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            })
        };
        crate::shell::jumptasks::not_opened(&name.unwrap_or_default(), (e.code().0 & 0xFFFF) as u32);
    }
    // SAFETY: pidl comes from SHGetIDListFromObject and is freed once, here.
    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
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
            t.truncate(57);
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
    jump_list_load(&aumid);
    let jl: Vec<String> = JL_NAMES.borrow().iter().cloned().collect();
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
    let mut tasks = crate::shell::jumptasks::of(&aumid);
    let ident = if snap.aumid.is_empty() { snap.launch.clone() } else { snap.aumid.clone() };
    let packaged = snap.aumid.contains('!');
    let can_admin = if packaged { crate::shell::elevate::packaged_program(&snap.aumid).is_some() } else { !snap.exe.is_empty() };
    if can_admin {
        tasks = crate::shell::jumptasks::without_own_admin(tasks, &snap.exe);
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
    if nwin > 0 {
        append_text(m, menu_flags(MF_STRING, MF_CHECKED, top), CMD_APP_TOP, "Always on top");
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        let label = if nwin > 1 { "Close all windows" } else { "Close window" };
        append_text(m, MF_STRING, CMD_APP_CLOSE, label);
    }
    // A dock is nearly all icons: without this there was hardly a place to right-click for it.
    if !super::widgets::wg_is_edit_mode() {
        // SAFETY: a separator has no text.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        append_text(m, MF_STRING, super::widgets::CMD_DESK_BAR, "Edit the taskbar");
    }
    let cmd = crate::shell::menu::track_menu(m, owner, pt, false);
    // SAFETY: m was made by CreatePopupMenu above and not destroyed yet.
    let _ = unsafe { DestroyMenu(m) };
    if super::widgets::wg_handle_desktop_cmd(cmd) {
        return;
    }
    if cmd >= CMD_RECENT0 && cmd < CMD_RECENT0 + jl_n as i32 {
        let item = JL_ITEMS.borrow().get((cmd - CMD_RECENT0) as usize).cloned();
        if let Some(item) = item {
            jump_list_open(owner, &item);
        }
    } else if cmd >= CMD_WIN0 && cmd < CMD_WIN0 + nw as i32 {
        let hw = snap.wins[(cmd - CMD_WIN0) as usize];
        // SAFETY: IsWindow is safe for any handle.
        if unsafe { IsWindow(Some(hw)) }.as_bool() {
            crate::shell::other_windows::activate_window(hw);
        }
    } else if let Some(t) = usize::try_from(cmd - CMD_TASK0).ok().and_then(|i| tasks.get(i)) {
        crate::shell::jumptasks::run(t);
    } else if cmd == CMD_APP_OPEN {
        crate::shell::open::launch_app(&snap.launch);
    } else if cmd == CMD_APP_CLOSE {
        for &hw in &snap.wins {
            super::other_windows::close_by_menu(hw);
        }
    } else if cmd == CMD_APP_RULE {
        let on = crate::features::snap::rules::rule_toggle(&snap.exe, snap.wins.first().copied().unwrap_or_default());
        crate::shell::toast::hk_toast(if on { "This app now always opens in this place" } else { "This app opens where it likes again" }, 0xE73F);
    } else if cmd == CMD_APP_TOP {
        crate::features::personal::set_on_top(&snap.wins, !top);
    } else if cmd == CMD_APP_WINDOWS {
        if ours {
            crate::shell::open::explorer::open_windows_version(&snap.exe);
        } else {
            let t = if packaged { format!("shell:AppsFolder\\{}", snap.aumid) } else { snap.exe.clone() };
            crate::shell::open::explorer::hk_temp_explorer(t);
        }
    } else if cmd == CMD_APP_PIN {
        toggle_pin(&snap);
    } else if cmd == CMD_APP_SPIN {
        start_pin_toggle_ident(&ident);
    } else if cmd == CMD_APP_GROUP {
        if let Some(i) = app_index_by_identity(&snap) {
            {
                let mut apps = APPS.borrow_mut();
                if apps[i].pin >= 0 {
                    apps[i].pin = 1 - apps[i].pin.min(1);
                }
            }
            save_apps();
            relayout();
        }
    } else if cmd == CMD_APP_ADMIN {
        if packaged {
            crate::shell::elevate::packaged(&snap.aumid, &snap.name);
        } else {
            crate::shell::elevate::file(&snap.exe, "");
        }
    } else if cmd == CMD_APP_LOC {
        if let Some((dir, _)) = snap.exe.rsplit_once('\\') {
            crate::shell::open::open_folder_window(dir);
        }
    }
    jump_list_free();
}


