//! The title bar with tabs, the command bar, history, sorting and shell verbs.
//! Deviation: GetPrivateProfileStringW via kernel32 FFI (the Win32_System_WindowsProgramming feature is now enabled, the declaration stays local).

use std::ffi::c_void;

use windows::core::{Interface, BOOL, PCSTR, PCWSTR, PSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, LPARAM, POINT, PROPERTYKEY, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateSolidBrush,
    DeleteObject, InvalidateRect, HDC, HGDIOBJ, };
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TTTOOLINFOW, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TOOLTIPS_CLASSW, WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    IContextMenu, IFolderView2, IShellView, BHID_SFUIObject,
    CMF_NORMAL, CMINVOKECOMMANDINFO, FVM_DETAILS, FVM_ICON, FVM_LIST, FVM_TILE, GCS_VERBW, SVGIO_BACKGROUND, FOLDERVIEWMODE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW,
    SendMessageW, CreateWindowExW, SetTimer, CW_USEDEFAULT, HMENU, MENUITEMINFOW, MIIM_ID,
    MIIM_SUBMENU, SW_SHOWNORMAL, WINDOW_STYLE,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WS_EX_TOPMOST, WS_POPUP,
};

use crate::files::nav::browse::{fm_hist_go, fm_nav_up};
use crate::files::nav::refresh::{fm_nav_refresh, fm_refresh_chrome, fm_refresh_selection};
use crate::files::nav::tabs::{
    fm_activate_tab, fm_close_tab, fm_move_tab, fm_new_tab, fm_new_tab_at, fm_no_hit, fm_reopen_closed_tab,
};
use crate::files::win::{fm_active, fm_current_view, fm_folder_view, fm_rgb, fm_status, fm_tab_path};
use crate::files::state::{
    FmHit, FmWin, FM_HIT_ADDR, FM_HIT_CHEV, FM_HIT_CMD, FM_HIT_CRUMB, FM_HIT_SPLIT, FM_HIT_TERMBTN, FM_HIT_NAV, FM_HIT_NONE, FM_HIT_VIEWBTN, FM_HIT_ZOOM, FM_HIT_FIND,
    FM_HIT_PLUS, FM_HIT_TAB, FM_HIT_TABCLOSE, FM_TIMER_SEL, FM_TOOL_ID, SORT_LABEL,
    };
use crate::fm_logic::{
    w12_fm_palette_for,
    w12_fm_cmd_enabled, w12_fm_sort_next, w12_hist_can_back, w12_hist_can_forward, w12_tabs_move, W12FC_COPY, W12FC_COUNT, W12FC_CUT, W12FC_DELETE,
    W12FC_NEWFOLDER, W12FC_PASTE, W12FC_RENAME, W12FC_SORT, W12FC_VIEW,
};
use crate::files::chrome;
use crate::wide::to_wide;
use crate::files::view::mode::apply_folder_view_mode;
use crate::files::view::sort::{fm_apply_sort, fm_sort_key};
use crate::files::view::theme::{fm_dark_shell, read_fm_dark};
use crate::files::nav::browse;

// ---- utilities ----

// ---- part 2: action, paint, and mouse functions ----

// ---- tab context menu ----

/// Tab context menu, like Windows 11 Explorer (plus reopen closed tab).
fn fm_tab_menu(w: &mut FmWin, index: i32, x: i32, y: i32) {
    use crate::files::popup::{show_animated_menu, FmMenuItem};
    let n = w.tabs.n;
    let path = fm_tab_path(w, index);
    let has_closed = crate::files::nav::tabs::can_reopen();
    let items = vec![
        FmMenuItem::action(1, "\u{E710}", "New tab", "Ctrl+T", false, true),
        FmMenuItem::action(2, "\u{E8C8}", "Duplicate tab", "", false, path.is_some()),
        FmMenuItem::action(3, "\u{E8A7}", "Move to new window", "", false, path.is_some()),
        FmMenuItem::sep(),
        FmMenuItem::action(4, "\u{E711}", "Close tab", "Ctrl+W", false, true),
        FmMenuItem::action(5, "", "Close other tabs", "", false, n > 1),
        FmMenuItem::action(6, "", "Close tabs to the right", "", false, index < n - 1),
        FmMenuItem::sep(),
        FmMenuItem::action(7, "\u{E7A7}", "Reopen closed tab", "Ctrl+Shift+T", false, has_closed),
    ];
    let mut pt = POINT { x, y };
    let _ = unsafe { ClientToScreen(w.h, &mut pt) };
    let anchor = RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: pt.y + 1 };
    let Some(id) = show_animated_menu(w.h, w.dark, w.accent, anchor, items) else { return };
    match id {
        1 => fm_new_tab(w),
        2 => {
            if let Some(p) = path {
                fm_new_tab_at(w, &p);
            }
        }
        3 => {
            if let Some(p) = path {
                if crate::files::frame::fm_open(Some(&p), false).is_some() {
                    // The new window is open: the original tab is closed (this may close this window if it was the last tab).
                    fm_close_tab(w, index);
                    return;
                }
                fm_status(w, "The new window could not be opened", true);
            }
        }
        4 => {
            fm_close_tab(w, index);
            return;
        }
        5 => {
            for j in (index + 1..n).rev() {
                fm_close_tab(w, j);
            }
            for j in (0..index).rev() {
                fm_close_tab(w, j);
            }
        }
        6 => {
            for j in (index + 1..n).rev() {
                fm_close_tab(w, j);
            }
        }
        7 => fm_reopen_closed_tab(w),
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Try pasting clipboard files (`CF_HDROP`) into the active filesystem folder via `aethercopy.exe`
/// when `[apps] copy` is enabled. Returns `true` if handed off, `false` to fall back to shell paste.
fn try_aethercopy_paste(w: &mut FmWin) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Shell::{DragQueryFileW, SHGetPathFromIDListW, HDROP};

    let copy_exe = if crate::apps::enabled(&crate::apps::COPY_DLG) {
        crate::apps::exe_path(&crate::apps::COPY_DLG)
    } else {
        let local = crate::log::exe_dir().join("aethercopy.exe");
        if local.is_file() {
            local
        } else {
            return false;
        }
    };
    let mut dst_buf = [0u16; 260];
    let has_dst = match fm_active(w) {
        Some(tab) if !tab.cur.is_null() => unsafe { SHGetPathFromIDListW(tab.cur, &mut dst_buf) }.as_bool(),
        _ => false,
    };
    if !has_dst {
        return false;
    }
    let dst_len = dst_buf.iter().position(|&c| c == 0).unwrap_or(dst_buf.len());
    let dst = String::from_utf16_lossy(&dst_buf[..dst_len]);
    if dst.is_empty() || !std::path::Path::new(&dst).is_dir() {
        return false;
    }

    let mut sources: Vec<String> = Vec::new();
    let mut is_move = false;
    unsafe {
        if OpenClipboard(Some(w.h)).is_err() {
            return false;
        }
        if let Ok(hdrop_h) = GetClipboardData(15 /* CF_HDROP */) {
            if !hdrop_h.0.is_null() {
                let hdrop = HDROP(hdrop_h.0);
                let count = DragQueryFileW(hdrop, u32::MAX, None);
                for i in 0..count {
                    let need = DragQueryFileW(hdrop, i, None);
                    if need > 0 {
                        let mut b = vec![0u16; need as usize + 1];
                        let got = DragQueryFileW(hdrop, i, Some(&mut b)) as usize;
                        if got > 0 {
                            let p = String::from_utf16_lossy(&b[..got]);
                            if std::path::Path::new(&p).exists() {
                                sources.push(p);
                            }
                        }
                    }
                }
            }
        }
        let fmt_w = to_wide("Preferred DropEffect");
        let fmt = RegisterClipboardFormatW(windows::core::PCWSTR(fmt_w.as_ptr()));
        if fmt != 0 {
            if let Ok(heff) = GetClipboardData(fmt) {
                if !heff.0.is_null() {
                    let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(heff.0)) as *const u32;
                    if !ptr.is_null() {
                        is_move = (*ptr & 2 /* DROPEFFECT_MOVE */) != 0;
                        let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(heff.0));
                    }
                }
            }
        }
        let _ = CloseClipboard();
    }
    if sources.is_empty() {
        return false;
    }
    let mut cmd = std::process::Command::new(copy_exe);
    if is_move {
        cmd.arg("--move");
    }
    cmd.arg(format!("--to={dst}"));
    for s in &sources {
        cmd.arg(s);
    }
    if cmd.spawn().is_ok() {
        fm_status(w, if is_move { "Moving files..." } else { "Copying files..." }, false);
        return true;
    }
    false
}

/// Run a canonical verb (cut, copy, paste, delete, rename, NewFolder)
/// through the shell context menu. `background` = the folder background menu; otherwise = the selected items.
pub(crate) fn fm_run_verb(w: &mut FmWin, background: bool, verb: &[u16]) {
    let verb_s = String::from_utf16_lossy(verb).trim_end_matches('\0').to_string();
    if background && verb_s.eq_ignore_ascii_case("paste") {
        if try_aethercopy_paste(w) {
            return;
        }
    }
    if !background && verb_s.eq_ignore_ascii_case("delete") && !crate::files::win::in_recycle_bin(w) {
        let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32) } < 0;
        crate::files::ops::delete::delete_selection(w, shift);
        return;
    }
    let in_bin = crate::files::win::in_recycle_bin(w);
    if !background && !in_bin && matches!(verb_s.as_str(), "cut" | "copy") {
        let ok = crate::files::ops::transfer::to_clipboard(w, verb_s == "cut");
        fm_status(w, if ok { "" } else { "Select an item first" }, !ok);
        return;
    }
    if !background && verb_s == "rename" {
        if !crate::files::ops::rename::rename_begin(w) {
            crate::files::ops::rename::rename_focused(w);
        }
        return;
    }
    // The menus of other programs stay outside. In the Recycle Bin there is only Windows' own, and sharing needs this
    // window.
    if !in_bin && verb_s != "Windows.ModernShare" {
        let what = if background {
            fm_active(w).and_then(|t| crate::files::foreign::inside(t.cur))
        } else {
            crate::files::win::selection(w).and_then(|a| crate::files::foreign::all(&a))
        };
        if let Some(what) = what {
            if verb_s != "properties" {
                crate::files::ops::undo::mark_shell_op();
            }
            if aether_shell_core::foreign_menu::verb(what, &verb_s) {
                fm_status(w, "", false);
                return;
            }
        }
    }
    // Non-mutating verbs (cut/copy/properties/undelete) must not invalidate newer entries on the undo stack.
    if !matches!(verb_s.to_ascii_lowercase().as_str(), "copy" | "cut" | "properties" | "undelete") {
        crate::files::ops::undo::mark_shell_op();
    }
    let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) else {
        return;
    };
    let cm = if background {
        unsafe { sv.GetItemObject::<IContextMenu>(SVGIO_BACKGROUND) }.ok()
    } else {
        fm_selection_menu(&sv)
    };
    let Some(cm) = cm else {
        let msg = if background {
            "This command is not available in this folder"
        } else {
            "Select an item first"
        };
        fm_status(w, msg, true);
        return;
    };
    let menu = unsafe { CreatePopupMenu() }.ok();
    let mut id = 0u32;
    if let Some(menu) = menu {
        // The QueryContextMenu HRESULT is ignored, same as C. Id range 1..=0x7FFF.
        let _ = unsafe { cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL) };
        id = fm_find_verb(&cm, menu, verb);
    }
    let mut ok = false;
    if id != 0 {
        let mut ici: CMINVOKECOMMANDINFO = unsafe { std::mem::zeroed() }; // SAFETY: C POD struct; zero is a valid value.
        ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
        ici.hwnd = w.h;
        // MAKEINTRESOURCEA(id - 1): the offset from idCmdFirst = 1.
        ici.lpVerb = PCSTR((id - 1) as usize as *const u8);
        ici.nShow = SW_SHOWNORMAL.0;
        ok = unsafe { cm.InvokeCommand(&ici) }.is_ok();
    }
    if let Some(menu) = menu {
        let _ = unsafe { DestroyMenu(menu) };
    }
    drop(cm);
    drop(sv);
    if ok {
        fm_status(w, "", false);
    } else if id != 0 {
        fm_status(w, "The command failed", true);
    } else {
        fm_status(w, "This command is not available in this folder", true);
    }
}

/// Context menu of the selected items; None when nothing is selected.
fn fm_selection_menu(sv: &IShellView) -> Option<IContextMenu> {
    let fv: IFolderView2 = sv.cast().ok()?;
    let psia = unsafe { fv.GetSelection(false) }.ok()?;
    if unsafe { psia.GetCount() }.unwrap_or(0) == 0 {
        return None;
    }
    unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) }.ok()
}

/// Find the command id (1..=0x7FFF) whose canonical verb equals `verb`;
/// recursive into submenus. 0 when not found.
fn fm_find_verb(cm: &IContextMenu, menu: HMENU, verb: &[u16]) -> u32 {
    let n = unsafe { GetMenuItemCount(Some(menu)) };
    for i in 0..n {
        let mut mi: MENUITEMINFOW = unsafe { std::mem::zeroed() }; // SAFETY: C POD struct; zero is a valid value.
        mi.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
        mi.fMask = MIIM_ID | MIIM_SUBMENU;
        if unsafe { GetMenuItemInfoW(menu, i as u32, true, &mut mi) }.is_err() {
            continue;
        }
        if !mi.hSubMenu.0.is_null() {
            let sub = fm_find_verb(cm, mi.hSubMenu, verb);
            if sub != 0 {
                return sub;
            }
            continue;
        }
        if !(1..=0x7FFF).contains(&mi.wID) {
            continue;
        }
        let mut buf = [0u16; 128];
        let got = unsafe {
            cm.GetCommandString((mi.wID - 1) as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), 128)
        };
        if got.is_ok() && wide_eq_icase(&buf, verb) {
            return mi.wID;
        }
    }
    0
}

/// UTF-16 comparison ignoring ASCII case (replaces `_wcsicmp` for ASCII verbs). A trailing NUL is ignored.
fn wide_eq_icase(buf: &[u16], verb: &[u16]) -> bool {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let verb = verb.strip_suffix(&[0u16]).unwrap_or(verb);
    buf[..len].iter().map(|&c| fold_ascii(c)).eq(verb.iter().map(|&c| fold_ascii(c)))
}

fn fold_ascii(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        c + 32
    } else {
        c
    }
}

/// Refresh File Explorer dark/light theme and wallpaper-adaptive accent live (on wallpaper or settings changes).
pub(crate) fn fm_refresh_theme(w: &mut FmWin) {
    let st = crate::ini::IniStore::new();
    aether_core::anim::set_preset_str(&st.get("shell", "animpreset").unwrap_or_default());
    aether_core::corners::set_str(&st.get("shell", "corners").unwrap_or_default());
    let lang_changed = crate::lang::start();
    let prev_dark = w.dark;
    w.dark = read_fm_dark(&st);
    chrome::DARK.store(w.dark, std::sync::atomic::Ordering::Relaxed);
    w.pal = w12_fm_palette_for(w.dark);
    if !w.edit_brush.0.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(w.edit_brush.0)) };
    }
    w.edit_brush = unsafe { CreateSolidBrush(fm_rgb(chrome::box_color(w.dark))) };
    fm_dark_shell(w);
    if !w.term.0.is_null() {
        crate::files::term::term_set_dark(w.term, w.dark);
    }
    let (r, g, b) = crate::app_frame::adaptive_accent(w.dark);
    w.accent = COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16));
    crate::files::places::sidebar::set_theme(w.sidebar, w.dark, w.accent);
    crate::files::details::set_theme(w.details_pane, w.dark, w.accent);
    crate::files::search_view::set_theme(w.h, w.dark, w.accent);
    crate::files::places::this_pc::set_theme(w.h, w.dark, w.accent);
    let dark_attr = BOOL(w.dark as i32);
    let corner: u32 = if aether_core::corners::part() == 0 { 1 } else { 0 };
    let cap = chrome::caption_color(w.dark);
    let cap_ref = fm_rgb(cap);
    unsafe {
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_attr as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_CAPTION_COLOR,
            &cap_ref as *const COLORREF as *const c_void,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
    if w.dark != prev_dark {
        crate::files::nav::tabs::fm_recreate_views_for_theme(w);
        let _ = unsafe { InvalidateRect(Some(w.h), None, true) };
    }
    if lang_changed {
        fm_refresh_chrome(w);
    }
}

/// Theme, colors, Mica, edit brush, a single-tool tooltip, and the selection status timer.
/// Called from WM_CREATE after the address box is created.
pub(crate) fn fm_init_bar(w: &mut FmWin) {
    let st = crate::ini::IniStore::new();
    w.dark = read_fm_dark(&st);
    chrome::DARK.store(w.dark, std::sync::atomic::Ordering::Relaxed);
    w.pal = w12_fm_palette_for(w.dark);
    if !w.term.0.is_null() {
        crate::files::term::term_set_dark(w.term, w.dark);
    }

    // Adaptive accent harmonized with desktop wallpaper / Windows accent (same palette engine as Taskbar & Settings).
    let (r, g, b) = crate::app_frame::adaptive_accent(w.dark);
    w.accent = COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16));

    // DWM attribute failures are ignored, same as C.
    let dark_attr = BOOL(w.dark as i32);
    // Without Mica: the tab row is drawn in a solid color; the window button area uses the same title bar color.
    let backdrop: i32 = 1; // DWMSBT_NONE
    let cap = chrome::caption_color(w.dark);
    let cap_ref = fm_rgb(cap);
    unsafe {
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_attr as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_CAPTION_COLOR,
            &cap_ref as *const COLORREF as *const c_void,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }

    if !w.edit_brush.0.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(w.edit_brush.0)) };
    }
    w.edit_brush = unsafe { CreateSolidBrush(fm_rgb(chrome::box_color(w.dark))) };
    fm_dark_shell(w);

    // One tooltip tool for the whole bar. The text is set by fm_update_tip when the cursor moves.
    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok().map(|m| HINSTANCE(m.0));
    w.tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            Some(w.h),
            None,
            hinst,
            None,
        )
    }
    .unwrap_or_default();
    if !w.tip.0.is_null() {
        let mut empty_text = [0u16; 1];
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: w.h,
            uId: FM_TOOL_ID,
            rect: RECT {
                left: 0,
                top: 0,
                right: 32767,
                bottom: 32767,
            },
            lpszText: PWSTR(empty_text.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(w.tip, TTM_ADDTOOLW, None, Some(LPARAM(&ti as *const TTTOOLINFOW as isize)));
        }
    }

    w.sidebar = crate::files::places::sidebar::create(w.h, w.dark, w.accent);
    crate::files::places::drop::register(w.h, false);
    w.details_pane = crate::files::details::create(w.h, w.dark, w.accent);

    unsafe {
        SetTimer(Some(w.h), FM_TIMER_SEL, 300, None);
    }
}

/// Draw the bar (chrome.rs, Windows 11 File Explorer style).
pub(crate) fn fm_paint(w: &mut FmWin, dc: HDC) {
    let (can_back, can_fwd) = match fm_active(w) {
        Some(t) => (w12_hist_can_back(&t.hist), w12_hist_can_forward(&t.hist)),
        None => (false, false),
    };
    chrome::paint(w, dc, [can_back, can_fwd, true, true]);
}

/// Cancel any in-progress tab drag cleanly (`WM_CAPTURECHANGED` / `Esc`).
pub(crate) fn fm_cancel_tab_drag(w: &mut FmWin) {
    w.press = fm_no_hit();
    w.dragging = false;
    w.drag_tab = -1;
    w.tab_drag = None;
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Start the ~120 ms smooth neighbor-slide timer for tab reordering.
pub(crate) fn fm_start_tab_anim(w: &mut FmWin) {
    if !w.tab_anim_on {
        w.tab_anim_on = true;
        w.tab_slide_tick = std::time::Instant::now();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(
                Some(w.h),
                crate::files::state::FM_TIMER_TAB_ANIM,
                16,
                None,
            );
        }
    }
}

/// Advance smooth (~120 ms) neighbor tab slide offsets; kills timer at 0.0% idle CPU when settled.
pub(crate) fn fm_tick_tab_anim(w: &mut FmWin) {
    let now = std::time::Instant::now();
    let dt = now.duration_since(w.tab_slide_tick).as_secs_f32().clamp(0.001, 0.05);
    w.tab_slide_tick = now;
    let factor = (-dt * 24.0).exp();
    let mut any = false;
    for off in &mut w.tab_slide {
        *off *= factor;
        if off.abs() < 0.5 {
            *off = 0.0;
        } else {
            any = true;
        }
    }
    if !any {
        w.tab_anim_on = false;
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(w.h),
                crate::files::state::FM_TIMER_TAB_ANIM,
            );
        }
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Bar mouse handling: highlight, press-release, 3-phase live tab dragging / tear-off / magnetic re-attach,
/// middle click closes a tab, double click on empty space = new tab.
pub(crate) fn fm_mouse(w: &mut FmWin, msg: u32, lp: LPARAM) -> crate::files::state::FmMouseAction {
    use crate::files::state::{FmMouseAction, FmTabDragPhase};
    let raw = lp.0 as u32;
    let x = (raw & 0xFFFF) as u16 as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as u16 as i16 as i32;
    match msg {
        WM_MOUSEMOVE => {
            if !w.tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: w.h,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                w.tracking = true;
            }
            let hit = chrome::hit_test(w, x, y);
            chrome::set_hot(w, hit);
            if w.press.kind == FM_HIT_SPLIT {
                crate::files::layout::split_drag(w, y);
            }
            if w.press.kind == FM_HIT_ZOOM {
                let t = chrome::zoom_t_at(w, x);
                crate::files::nav::refresh::zoom_set(w, t);
            }
            if w.press.kind == FM_HIT_TAB {
                if let Some(mut td) = w.tab_drag {
                    let g = chrome::geo(w);
                    let cfg = crate::files::state::TabStripConfig::browser_like();
                    if td.update_motion(x, y, g.dpi.max(96) as u32, &cfg) {
                        w.dragging = true;
                    }
                    let mut pt = POINT::default();
                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) };

                    // Sole-tab window: dragging immediately moves the whole window 1:1 (Phase 2 Detached).
                    if td.phase == FmTabDragPhase::Reorder && w.tabs.n <= 1 && td.moved {
                        let mut wr = RECT::default();
                        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(w.h, &mut wr) }.is_ok() {
                            if unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(w.h) }.as_bool() {
                                let _ = unsafe {
                                    windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                        w.h,
                                        windows::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                                    )
                                };
                                td.win_grab_x = g.x0 + td.grab_x;
                                td.grab_y = g.tab_h / 2;
                            } else {
                                td.win_grab_x = (pt.x - wr.left).max(0);
                                td.grab_y = (pt.y - wr.top).clamp(8, g.tab_h.max(24));
                            }
                        }
                        td.phase = FmTabDragPhase::Detached;
                    }

                    match td.phase {
                        FmTabDragPhase::Reorder => {
                            if w.drag_tab >= 0
                                && td.should_tear_off(y, 0, g.tab_h, w.tabs.n.max(0) as usize, g.dpi.max(96) as u32, &cfg)
                            {
                                w.tab_drag = Some(td);
                                return FmMouseAction::LiveDetach {
                                    idx: w.drag_tab,
                                    grab_x: td.grab_x,
                                    grab_y: td.grab_y,
                                    sx: pt.x,
                                    sy: pt.y,
                                };
                            }
                            // Phase 1: 1:1 floating tab + smooth neighbor slide when crossing neighbor midpoint.
                            let from = w.drag_tab;
                            let tw = g.tab_w.max(1);
                            let max_l = (g.x0 + (w.tabs.n - 1).max(0) * tw).max(g.x0);
                            let float_l = td.float_left().clamp(g.x0, max_l);
                            let drag_mid = float_l + tw / 2;
                            let mut slot = from;
                            if from >= 0 && from + 1 < w.tabs.n {
                                let right_mid = g.x0 + (from + 1) * tw + tw / 2;
                                if drag_mid >= right_mid {
                                    slot = from + 1;
                                }
                            }
                            if slot == from && from > 0 {
                                let left_mid = g.x0 + (from - 1) * tw + tw / 2;
                                if drag_mid <= left_mid {
                                    slot = from - 1;
                                }
                            }
                            if slot >= 0 && slot < w.tabs.n && slot != from {
                                w12_tabs_move(&mut w.tabs, from, slot);
                                fm_move_tab(w, from, slot);
                                // Keep slide_off aligned with swapped tabs & kick smooth neighbor glide.
                                let (a, b) = (from as usize, slot as usize);
                                w.tab_slide.swap(a, b);
                                w.tab_slide[a] += if slot > from { tw as f32 } else { -(tw as f32) };
                                w.drag_tab = slot;
                                w.press.index = slot;
                                w.dragging = true;
                                fm_start_tab_anim(w);
                            }
                            w.tab_drag = Some(td);
                            let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
                        }
                        FmTabDragPhase::Detached => {
                            // Phase 2: move the 1-tab window 1:1 with the cursor in real time!
                            let (nx, ny) = td.detached_window_origin(pt.x, pt.y);
                            let _ = unsafe {
                                windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                                    w.h,
                                    None,
                                    nx,
                                    ny,
                                    0,
                                    0,
                                    windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                                )
                            };
                            w.tab_drag = Some(td);
                            // Phase 3: live magnetic re-attach when cursor enters another Files window's tab bar!
                            if !td.is_guarded() {
                                if let Some(target) = crate::files::frame::fm_find_other_tabbar_at(w.h, pt.x, pt.y) {
                                    return FmMouseAction::LiveAttach {
                                        idx: 0,
                                        target,
                                        grab_x: td.grab_x,
                                        grab_y: td.grab_y,
                                        sx: pt.x,
                                        sy: pt.y,
                                    };
                                }
                            }
                        }
                    }
                }
            }
        }
        WM_MOUSELEAVE => {
            w.tracking = false;
            chrome::set_hot(w, fm_no_hit());
        }
        WM_LBUTTONDOWN => {
            let hit = chrome::hit_test(w, x, y);
            fm_press_hit(w, hit, x, y);
            if hit.kind == FM_HIT_ZOOM {
                let t = chrome::zoom_t_at(w, x);
                crate::files::nav::refresh::zoom_set(w, t);
            }
        }
        WM_LBUTTONDBLCLK => {
            // The second click arrives as this message (CS_DBLCLKS).
            let hit = chrome::hit_test(w, x, y);
            if hit.kind == FM_HIT_NONE && y < chrome::geo(w).tab_h {
                fm_new_tab(w);
            } else if hit.kind == FM_HIT_SPLIT {
                crate::files::layout::split_reset(w);
            } else {
                fm_press_hit(w, hit, x, y);
            }
        }
        WM_LBUTTONUP => fm_lbutton_up(w, x, y),
        0x0205 => {
            // WM_RBUTTONUP: menu tab.
            let hit = chrome::hit_test(w, x, y);
            if hit.kind == FM_HIT_TAB || hit.kind == FM_HIT_TABCLOSE {
                fm_tab_menu(w, hit.index, x, y);
            }
        }
        WM_MBUTTONDOWN => {
            // Middle click on a tab = close the tab.
            let hit = chrome::hit_test(w, x, y);
            if hit.kind == FM_HIT_TAB || hit.kind == FM_HIT_TABCLOSE {
                fm_close_tab(w, hit.index);
            } else if hit.kind == FM_HIT_CRUMB {
                // Middle click on a breadcrumb = open that folder in a new tab.
                if let Some(p) = chrome::crumb_path(w, hit.index) {
                    fm_new_tab_at(w, &p);
                }
            }
        }
        _ => {}
    }
    FmMouseAction::None
}

/// Left button press on the bar: store the press, capture the cursor, highlight (FmPressHit).
fn fm_press_hit(w: &mut FmWin, hit: FmHit, x: i32, y: i32) {
    w.press = hit;
    w.dragging = false;
    w.drag_tab = if hit.kind == FM_HIT_TAB { hit.index } else { -1 };
    if hit.kind == FM_HIT_TAB && hit.index >= 0 {
        if w.tabs.active != hit.index {
            w.tabs.active = hit.index;
            fm_activate_tab(w);
        }
        let g = chrome::geo(w);
        let tab_l = g.x0 + hit.index * g.tab_w;
        let mut pt = POINT::default();
        let mut wr = RECT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) };
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(w.h, &mut wr) };
        w.tab_drag = Some(crate::files::state::FmTabDrag {
            phase: crate::files::state::FmTabDragPhase::Reorder,
            grab_x: (x - tab_l).clamp(0, g.tab_w.max(1)),
            grab_y: (pt.y - wr.top).clamp(8, g.tab_h.max(24)),
            win_grab_x: (pt.x - wr.left).max(0),
            cursor_x: x,
            start_x: x,
            start_y: y,
            moved: false,
            guard_until: std::time::Instant::now(),
        });
    } else {
        w.tab_drag = None;
    }
    if hit.kind != FM_HIT_NONE {
        let _ = unsafe { SetCapture(w.h) };
    }
    chrome::set_hot(w, hit);
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Left button release: act only when released over the same button that was pressed.
fn fm_lbutton_up(w: &mut FmWin, x: i32, y: i32) {
    let press = w.press;
    let was_dragging = w.dragging;
    let hit = chrome::hit_test(w, x, y);
    let cap = unsafe { GetCapture() };
    if cap.0 == w.h.0 {
        let _ = unsafe { ReleaseCapture() };
    }
    w.press = fm_no_hit();
    w.dragging = false;
    w.drag_tab = -1;
    w.tab_drag = None;
    if was_dragging || press.kind == FM_HIT_NONE || hit != press {
        // Released after a live drag or outside the pressed button: finish visually cleanly.
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
        return;
    }
    match hit.kind {
        FM_HIT_TAB => {
            if w.tabs.active != hit.index {
                w.tabs.active = hit.index;
                fm_activate_tab(w);
            }
        }
        FM_HIT_TABCLOSE => {
            // May destroy the window: do not touch w afterwards.
            fm_close_tab(w, hit.index);
            return;
        }
        FM_HIT_PLUS => {
            fm_new_tab(w);
            return;
        }
        FM_HIT_NAV => match hit.index {
            0 => fm_hist_go(w, -1),
            1 => fm_hist_go(w, 1),
            2 => fm_nav_up(w),
            _ => fm_nav_refresh(w),
        },
        FM_HIT_CMD => fm_bar_command(w, hit.index),
        FM_HIT_CRUMB => browse::crumb_go(w, hit.index),
        FM_HIT_CHEV => {
            let r = w.chev_rects.iter().find(|(k, _)| *k == hit.index).map(|(_, r)| *r);
            if let Some(r) = r {
                crate::files::extras::chevron_menu(w, hit.index, r);
            }
        }
        FM_HIT_TERMBTN => crate::files::nav::terminal::term_toggle(w),
        FM_HIT_FIND => {
            let r = chrome::find_rect(&chrome::geo(w));
            crate::files::search_ui::filter_menu(w, r);
        }
        FM_HIT_ADDR => {
            chrome::addr_edit(w, true);
            return;
        }
        FM_HIT_VIEWBTN => {
            fm_apply_view(w, if hit.index == 0 { 0 } else { 3 });
            fm_refresh_selection(w);
        }
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

/// Bar button command when available (FmBarCommand).
fn fm_bar_command(w: &mut FmWin, c: i32) {
    if c == chrome::CMD_MORE {
        let r = chrome::cmd_rect(w, c as usize);
        crate::files::extras::more_menu(w, r);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
        return;
    }
    if c == chrome::CMD_TAGS {
        let r = chrome::cmd_rect(w, c as usize);
        crate::files::extras::tags_menu(w, r);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
        return;
    }
    if c == chrome::CMD_DETAILS {
        crate::files::nav::refresh::pane_toggle(w, true);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
        return;
    }
    if c < 0 || (c as usize) >= W12FC_COUNT || !w12_fm_cmd_enabled(c, w.has_sel) {
        return;
    }
    match c {
        W12FC_NEWFOLDER => {
            let r = chrome::cmd_rect(w, c as usize);
            if crate::files::win::in_recycle_bin(w) {
                crate::files::extras::recycle_menu(w, r);
            } else {
                crate::files::extras::new_menu(w, r);
            }
        }
        W12FC_CUT => fm_run_verb(w, false, &to_wide("cut")),
        W12FC_COPY => fm_run_verb(w, false, &to_wide("copy")),
        W12FC_PASTE => fm_run_verb(w, true, &to_wide("paste")),
        W12FC_RENAME => fm_run_verb(w, false, &to_wide("rename")),
        W12FC_DELETE => fm_run_verb(w, false, &to_wide("delete")),
        W12FC_SORT => fm_sort_menu(w),
        W12FC_VIEW => fm_view_menu(w),
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}

// The "See more" menu moved to extras::more_menu.

/// Sort column menu; the choice is applied to the active folder right away (FmBarCommand SORT).
/// 2026-11-24: like Windows 11 Explorer, plus Ascending/Descending and a "Group by" submenu (IFolderView2::SetGroupBy).
fn fm_sort_menu(w: &mut FmWin) {
    use crate::files::popup::{show_animated_menu, FmMenuItem};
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
fn fm_view_menu(w: &mut FmWin) {
    use crate::files::extras::{adv_on, ADV_CHECK, ADV_COMPACT, ADV_EXT, ADV_HIDDEN};
    use crate::files::popup::{show_animated_menu, FmMenuItem};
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
        220 => crate::files::extras::toggle_adv(w, ADV_COMPACT),
        232 => crate::files::extras::toggle_adv(w, ADV_CHECK),
        233 => crate::files::extras::toggle_adv(w, ADV_EXT),
        234 => crate::files::extras::toggle_adv(w, ADV_HIDDEN),
        _ => {}
    }
}

/// Apply a view mode to the active folder (FmApplyView): 0 details, 1 list, 2 medium icons, 3 large icons, 4 tiles.
fn fm_apply_view(w: &mut FmWin, mode: i32) {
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
