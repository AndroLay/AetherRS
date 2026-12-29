//! Opening windows, the command line, shortcuts, the message loop and the entry point.
//! GetCommandLineW comes from the windows crate (Win32_System_Environment enabled).

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::slice::from_raw_parts;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, HBRUSH};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{InitCommonControlsEx, EM_SETSEL, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{IInputObject, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowExW, GetAncestor, GetMessageW, GetWindowTextW, LoadCursorW,
    RegisterClassExW, SendMessageW, ShowWindow, TranslateMessage, CS_DBLCLKS, CW_USEDEFAULT, GA_ROOT, HWND_MESSAGE,
    IDC_ARROW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MSG, SW_SHOW, SW_SHOWNORMAL,
    WINDOW_EX_STYLE, WM_COPYDATA, WM_KEYDOWN, WM_SYSKEYDOWN, WNDCLASSEXW, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    WINDOW_STYLE,
};

use crate::fm_logic::{
    w12_fm_accel, w12_fm_explorer_args, w12_fm_parse_args, w12_tabs_add, w12_tabs_cycle, W12FmPalette, W12Tabs,
    W12FA_BACK, W12FA_CLOSE_TAB, W12FA_FOCUS_ADDRESS, W12FA_FOCUS_SEARCH, W12FA_FORWARD, W12FA_NEW_FOLDER,
    W12FA_NEW_TAB, W12FA_NEW_WINDOW, W12FA_NEXT_TAB, W12FA_NONE, W12FA_PREV_TAB, W12FA_REFRESH, W12FA_TAB_N, W12FA_UP,
};
use crate::files::app::{
    fm_active, fm_browse, fm_current_view, fm_focus, fm_focus_view, fm_navigate_to, fm_refresh_chrome, fm_tab_empty,
    fm_tab_init, fm_win_rc, fm_with_win,
};
use crate::files::bar::{
    fm_activate_tab, fm_close_tab, fm_hist_go, fm_nav_refresh, fm_nav_up, fm_navigate_home, fm_new_tab, fm_run_verb,
};
use crate::files::search_ui::{fm_search_cancel, fm_search_start};
use crate::files::state::{CLASS_FRAME, COPY_TAG, FmHit, FmTab, FmWin, FM_MAX_WINDOWS, MUTEX_NAME, WINS};
use crate::files::wndproc::{fm_msg_proc, fm_wnd_proc};
use crate::wide::{from_wide, pcw, to_wide, to_wide_z};


/// The first state of a window. Boxed, then installed via into_raw.
/// Initial window size in pixels for the system DPI (1100x720 DIP).
fn px_sys(dip: i32) -> i32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as i32;
    let dpi = if dpi > 0 { dpi } else { 96 };
    dip * dpi / 96
}

fn fm_win_new() -> Box<FmWin> {
    Box::new(FmWin {
        h: HWND(null_mut()),
        addr: HWND(null_mut()),
        search: HWND(null_mut()),
        tabs: W12Tabs::default(),
        tab: std::array::from_fn(|_| fm_tab_empty()),
        status: [0u16; 256],
        status_error: false,
        tip: HWND(null_mut()),
        pal: W12FmPalette::default(),
        dark: false,
        accent: COLORREF(0),
        edit_brush: HBRUSH(null_mut()),
        hot: FmHit::default(),
        press: FmHit::default(),
        dragging: false,
        drag_tab: -1,
        tab_drag: None,
        tab_slide: [0.0; crate::fm_logic::W12FM_MAXTABS],
        tab_slide_tick: std::time::Instant::now(),
        tab_anim_on: false,
        tracking: false,
        has_sel: false,
        search_gen: 0,
        font: windows::Win32::Graphics::Gdi::HFONT(null_mut()),
        himl: 0,
        editing: false,
        crumbs: Vec::new(),
        crumb_rects: Vec::new(),
        n_items: 0,
        n_sel: 0,
        details: true,
        term: HWND::default(),
        term_on: false,
        term_h: crate::files::state::FM_TERMH_DIP,
        split_drag: false,
        split: (-1, -1),
        ops: Default::default(),
        chev_rects: Vec::new(),
        sidebar: HWND::default(),
        sidebar_w: crate::files::sidebar::load_sidebar_width(),
        side_px: 0,
        det_px: 0,
        details_pane: HWND::default(),
        details_w: crate::files::details::load_details_width(),
        view_mode: 4, // FVM_DETAILS default
        view_icon_sz: 16,
        tags_bar: crate::aether_settings::model::Store::new()
            .get("files", "tags_bar")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map(|n| n != 0)
            .unwrap_or(true),
    })
}

/// Number of live windows in WINS.
pub(crate) fn fm_count() -> usize {
    WINS.borrow().len()
}

/// Bind the newly created HWND to its pending `Rc<RefCell<FmWin>>` slot during `WM_NCCREATE`.
pub(crate) fn fm_bind_hwnd(raw_rc: *const c_void, h: HWND) {
    let mut ws = WINS.borrow_mut();
    if let Some(slot) = ws.iter_mut().find(|(_, rc)| std::rc::Rc::as_ptr(rc) as *const c_void == raw_rc) {
        slot.0 = h;
        if let Ok(mut w) = slot.1.try_borrow_mut() {
            w.h = h;
        }
    }
}

/// Remove and return the `Rc<RefCell<FmWin>>` whose HWND matches (used by WM_NCDESTROY).
pub(crate) fn fm_take_by_hwnd(h: HWND) -> Option<std::rc::Rc<std::cell::RefCell<FmWin>>> {
    let mut ws = WINS.borrow_mut();
    let idx = ws.iter().position(|(hwnd, _)| *hwnd == h)?;
    Some(ws.swap_remove(idx).1)
}

/// Remove the slot if it still holds `raw_rc`. Used by the CreateWindowExW failure path.
fn fm_release_slot(raw_rc: *const c_void) {
    let mut ws = WINS.borrow_mut();
    if let Some(idx) = ws.iter().position(|(_, rc)| std::rc::Rc::as_ptr(rc) as *const c_void == raw_rc) {
        ws.swap_remove(idx);
    }
}

/// Module instance for CreateWindowExW (equivalent of GetModuleHandleW(nullptr)).
pub(crate) fn fm_hinstance() -> HINSTANCE {
    // SAFETY: a null name means the process's main module.
    match unsafe { GetModuleHandleW(PCWSTR::null()) } {
        Ok(m) => HINSTANCE(m.0),
        Err(_) => HINSTANCE(null_mut()),
    }
}

/// FmOpen. Full window: use the first window. Returns the HWND, or None on failure.
/// Registry value holding the window size and position.
pub(crate) const PLACE_KEY: &str = "FilesWindow";

pub(crate) fn fm_open(path: Option<&str>, select: bool) -> Option<HWND> {
    let empty = path.map_or(true, |s| s.is_empty());
    if WINS.borrow().len() >= FM_MAX_WINDOWS {
        let rc = WINS.borrow().first().map(|(_, rc)| rc.clone())?;
        let mut w = rc.try_borrow_mut().ok()?;
        if !empty {
            if let Some(s) = path {
                fm_navigate_to(&mut w, s, select);
            }
        }
        fm_focus(&w);
        return Some(w.h);
    }
    let rc = std::rc::Rc::new(std::cell::RefCell::new(*fm_win_new()));
    let raw_rc = std::rc::Rc::as_ptr(&rc) as *const c_void;
    WINS.borrow_mut().push((HWND(null_mut()), rc.clone()));
    let cls = to_wide_z(CLASS_FRAME);
    let title = to_wide_z("File Explorer");
    let inst = fm_hinstance();
    // Clamp initial window size to monitor work area so 1280x720 screens never clip
    // while 2K / 4K / 8K displays scale proportionally via system DPI.
    let (init_w, init_h) = {
        let mut wa = windows::Win32::Foundation::RECT::default();
        let ok = unsafe {
            windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
                windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
                0,
                Some(&mut wa as *mut windows::Win32::Foundation::RECT as *mut c_void),
                Default::default(),
            )
        }
        .is_ok();
        let want_w = px_sys(1160);
        let want_h = px_sys(720);
        if ok && wa.right > wa.left && wa.bottom > wa.top {
            let max_w = (wa.right - wa.left - 32).max(640);
            let max_h = (wa.bottom - wa.top - 32).max(480);
            (want_w.min(max_w), want_h.min(max_h))
        } else {
            (want_w, want_h)
        }
    };
    // SAFETY: local UTF-16 buffers live for the call; lpCreateParams = raw_rc (read by WM_NCCREATE).
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            pcw(&title),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            init_w,
            init_h,
            None,
            None,
            Some(inst),
            Some(raw_rc),
        )
    };
    let h = match created {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            fm_release_slot(raw_rc);
            return None;
        }
    };
    let init_ok = {
        let mut w = rc.borrow_mut();
        let id = w12_tabs_add(&mut w.tabs, false);
        id >= 0 && fm_tab_init(&mut w, 0)
    };
    if !init_ok {
        // DestroyWindow triggers WM_NCDESTROY, which releases the slot.
        let _ = unsafe { DestroyWindow(h) };
        return None;
    }
    {
        let mut w = rc.borrow_mut();
        if empty {
            fm_navigate_home(&mut w);
        } else if let Some(s) = path {
            fm_navigate_to(&mut w, s, select);
        }
    }
    let side = rc.borrow().sidebar;
    crate::files::sidebar::settle(side, 200);
    // The first window returns to where the last one was closed; further ones cascade from Windows' default.
    let own = !SEPARATE.load(std::sync::atomic::Ordering::Relaxed) && !crate::files::picker::active();
    if !crate::files::picker::active() {
        crate::guide::on(h, "files");
    }
    if !(own && WINS.borrow().len() == 1 && crate::app_frame::restore_window(h, PLACE_KEY)) {
        crate::app_frame::show_first(h);
    }
    if let Ok(mut w) = rc.try_borrow_mut() {
        fm_focus(&w);
        if let Some(t) = fm_active(&mut w) {
            fm_focus_view(t);
        }
    }
    Some(h)
}

/// Find the topmost (Z-order) live File Explorer window in this single-process host whose tab bar
/// contains screen `(sx, sy)` with ~12 DIP magnetic hysteresis margin.
pub(crate) fn fm_find_other_tabbar_at(src: HWND, sx: i32, sy: i32) -> Option<HWND> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetTopWindow, GetWindow, GetWindowRect, IsIconic, IsWindowVisible, GW_HWNDNEXT,
    };
    let list: Vec<HWND> = WINS.borrow().iter().map(|(h, _)| *h).collect();
    if list.len() <= 1 {
        return None;
    }
    unsafe {
        let mut cur = GetTopWindow(None).ok();
        while let Some(h) = cur {
            if h != src && list.contains(&h) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut wr = RECT::default();
                if GetWindowRect(h, &mut wr).is_ok() {
                    let dpi = (GetDpiForWindow(h) as i32).max(96);
                    let hyst = (12 * dpi + 48) / 96;
                    let strip_h = (crate::files::state::FM_TABH_DIP * dpi + 48) / 96 + hyst;
                    if sx >= wr.left - hyst
                        && sx <= wr.right + hyst
                        && sy >= wr.top - hyst
                        && sy <= wr.top + strip_h
                    {
                        return Some(h);
                    }
                }
            }
            cur = GetWindow(h, GW_HWNDNEXT).ok().filter(|n| !n.0.is_null());
        }
    }
    None
}

/// Remove a live `FmTab` at `pos` from `w` WITHOUT destroying its `IExplorerBrowser` (for live tear-off / re-attach).
fn fm_take_live_tab(w: &mut FmWin, pos: usize) -> Option<(FmTab, bool)> {
    let n = w.tabs.n as usize;
    if pos >= n || n == 0 {
        return None;
    }
    crate::files::split::on_close(w, pos as i32);
    let tab = std::mem::replace(&mut w.tab[pos], fm_tab_empty());
    for i in pos..n - 1 {
        w.tab[i] = std::mem::replace(&mut w.tab[i + 1], fm_tab_empty());
        w.tabs.id[i] = w.tabs.id[i + 1];
        w.tab_slide[i] = w.tab_slide[i + 1];
    }
    w.tab_slide[n - 1] = 0.0;
    w.tabs.n -= 1;
    let empty = w.tabs.n <= 0;
    if !empty {
        if w.tabs.active >= w.tabs.n {
            w.tabs.active = w.tabs.n - 1;
        }
        fm_activate_tab(w);
    }
    Some((tab, empty))
}

/// Phase 2 Live Tear-Off for File Explorer: creates a new window in the same process, reparents
/// the dragged tab's live `IExplorerBrowser` via `SetParent` (zero reload!), positions it right under
/// the cursor, transfers `SetCapture`, and immediately enters `Detached` live-follow drag.
pub(crate) fn fm_live_detach_tab(src: HWND, idx: i32, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetForegroundWindow, SetWindowPos, SWP_FRAMECHANGED, SWP_NOZORDER,
    };
    if fm_count() >= FM_MAX_WINDOWS || idx < 0 {
        return;
    }
    let taken = fm_with_win(src, |w| {
        if w.tabs.n <= 1 || idx >= w.tabs.n {
            return None;
        }
        w.press = FmHit::default();
        w.dragging = false;
        w.drag_tab = -1;
        w.tab_drag = None;
        let mut wr = RECT::default();
        let _ = unsafe { GetWindowRect(src, &mut wr) };
        let sz = ((wr.right - wr.left).max(640), (wr.bottom - wr.top).max(480));
        fm_take_live_tab(w, idx as usize).map(|(tab, _)| (tab, sz))
    })
    .flatten();
    let Some((mut tab, (win_w, win_h))) = taken else { return };

    let rc = std::rc::Rc::new(std::cell::RefCell::new(*fm_win_new()));
    let raw_rc = std::rc::Rc::as_ptr(&rc) as *const c_void;
    WINS.borrow_mut().push((HWND(null_mut()), rc.clone()));
    let cls = to_wide_z(CLASS_FRAME);
    let title = to_wide_z("File Explorer");
    let inst = fm_hinstance();
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            pcw(&title),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            sx - grab_x - 8,
            (sy - grab_y).max(0),
            win_w,
            win_h,
            None,
            None,
            Some(inst),
            Some(raw_rc),
        )
    };
    let h = match created {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            fm_release_slot(raw_rc);
            return;
        }
    };
    let dpi = (unsafe { GetDpiForWindow(h) } as i32).max(96);
    let x0 = (8 * dpi + 48) / 96;
    let win_grab_x = (x0 + grab_x).max(24);
    let win_grab_y = grab_y.clamp(8, (crate::files::state::FM_TABH_DIP * dpi + 48) / 96);
    let _ = unsafe {
        SetWindowPos(
            h,
            None,
            sx - win_grab_x,
            sy - win_grab_y,
            win_w,
            win_h,
            SWP_NOZORDER | SWP_FRAMECHANGED,
        )
    };
    {
        let mut w = rc.borrow_mut();
        let new_id = w12_tabs_add(&mut w.tabs, false);
        let reparented = crate::files::app::fm_tab_reparent_to(&mut tab, h, new_id);
        w.tab[0] = tab;
        if !reparented {
            // Fallback if SetParent ever fails on an uninitialized tab.
            let _ = fm_tab_init(&mut w, 0);
        }
        w.tabs.active = 0;
        w.press = FmHit { kind: crate::files::state::FM_HIT_TAB, index: 0 };
        w.dragging = true;
        w.drag_tab = 0;
        w.tab_drag = Some(crate::files::state::FmTabDrag {
            phase: crate::files::state::FmTabDragPhase::Detached,
            grab_x,
            grab_y: win_grab_y,
            win_grab_x,
            cursor_x: win_grab_x,
            start_x: win_grab_x,
            start_y: win_grab_y,
            moved: true,
            guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
        });
        fm_activate_tab(&mut w);
    }
    let side = rc.borrow().sidebar;
    crate::files::sidebar::settle(side, 200);
    let _ = unsafe { ShowWindow(h, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(h) };
    let _ = unsafe { SetCapture(h) };
}

/// Phase 3 Live Magnetic Re-Attach for File Explorer: reparents the dragged tab's live
/// `IExplorerBrowser` directly into `target` at the cursor slot via `SetParent` (zero reload!),
/// opens a smooth animated gap for neighbors, transfers `SetCapture` to `target`, continues Phase 1
/// Reorder while LMB is still held, and closes the temporary 1-tab source window.
pub(crate) fn fm_live_attach_tab(src: HWND, idx: i32, target: HWND, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if src == target || target.0.is_null() || idx < 0 {
        return;
    }
    // Ensure target has room for another tab before removing from source.
    let target_has_room = fm_with_win(target, |tw| (tw.tabs.n as usize) < crate::fm_logic::W12FM_MAXTABS)
        .unwrap_or(false);
    if !target_has_room {
        return;
    }
    let taken = fm_with_win(src, |w| {
        w.press = FmHit::default();
        w.dragging = false;
        w.drag_tab = -1;
        w.tab_drag = None;
        fm_take_live_tab(w, idx as usize)
    })
    .flatten();
    let Some((mut tab, src_empty)) = taken else { return };

    let mut pt = POINT { x: sx, y: sy };
    let _ = unsafe { ScreenToClient(target, &mut pt) };

    let attached = fm_with_win(target, |tw| {
        let g = crate::files::chrome::geo(tw);
        let old_n = tw.tabs.n as usize;
        let mut ins = old_n;
        for i in 0..old_n {
            let mid = g.x0 + i as i32 * g.tab_w + g.tab_w / 2;
            if pt.x < mid {
                ins = i;
                break;
            }
        }
        let new_id = w12_tabs_add(&mut tw.tabs, false);
        if new_id < 0 {
            return false;
        }
        let last = (tw.tabs.n - 1) as usize;
        // Shift slots right from `ins..last` to open space at `ins`.
        for i in (ins..last).rev() {
            tw.tab[i + 1] = std::mem::replace(&mut tw.tab[i], fm_tab_empty());
            tw.tabs.id[i + 1] = tw.tabs.id[i];
            tw.tab_slide[i + 1] = tw.tab_slide[i] - g.tab_w as f32;
        }
        tw.tabs.id[ins] = new_id;
        let _ = crate::files::app::fm_tab_reparent_to(&mut tab, target, new_id);
        tw.tab[ins] = tab;
        tw.tab_slide[ins] = 0.0;
        tw.tabs.active = ins as i32;
        tw.press = FmHit { kind: crate::files::state::FM_HIT_TAB, index: ins as i32 };
        tw.dragging = true;
        tw.drag_tab = ins as i32;
        tw.tab_drag = Some(crate::files::state::FmTabDrag {
            phase: crate::files::state::FmTabDragPhase::Reorder,
            grab_x: grab_x.clamp(0, g.tab_w.max(1)),
            grab_y,
            win_grab_x: pt.x,
            cursor_x: pt.x,
            start_x: pt.x,
            start_y: pt.y,
            moved: true,
            guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
        });
        crate::files::bar::fm_start_tab_anim(tw);
        fm_activate_tab(tw);
        true
    })
    .unwrap_or(false);

    if attached {
        let _ = unsafe { SetForegroundWindow(target) };
        let _ = unsafe { SetCapture(target) };
        if src_empty {
            let _ = unsafe { DestroyWindow(src) };
        }
    }
}

/// Open a new window, then point its first tab at the active tab's folder.
fn fm_new_window(w: &mut FmWin) {
    let cur = match fm_active(w) {
        Some(t) => t.cur,
        None => return,
    };
    if cur.is_null() || fm_count() >= FM_MAX_WINDOWS {
        return;
    }
    let h = match fm_open(None, false) {
        Some(h) => h,
        None => return,
    };
    fm_with_win(h, |nw| {
        if let Some(nt) = fm_active(nw) {
            let _ = fm_browse(nt, cur as *const ITEMIDLIST);
        }
    });
}

/// Run one accelerator action on window w.
pub(crate) fn fm_command(w: &mut FmWin, cmd: i32, tab_n: i32) {
    match cmd {
        W12FA_BACK => fm_hist_go(w, -1),
        W12FA_FORWARD => fm_hist_go(w, 1),
        W12FA_NEW_TAB => fm_new_tab(w),
        W12FA_CLOSE_TAB => {
            let active = w.tabs.active;
            fm_close_tab(w, active);
        }
        W12FA_NEXT_TAB | W12FA_PREV_TAB => {
            let dir = if cmd == W12FA_NEXT_TAB { 1 } else { -1 };
            w12_tabs_cycle(&mut w.tabs, dir);
            fm_activate_tab(w);
        }
        W12FA_TAB_N => {
            let n = w.tabs.n;
            let target = if tab_n < 0 { n - 1 } else { tab_n };
            if target >= 0 && target < n && target != w.tabs.active {
                w.tabs.active = target;
                fm_activate_tab(w);
            }
        }
        W12FA_NEW_FOLDER => crate::files::ops::new_folder(w),
        W12FA_UP => fm_nav_up(w),
        W12FA_REFRESH => fm_nav_refresh(w),
        W12FA_FOCUS_ADDRESS => {
            // The address box enters typing mode (EDIT shown over the breadcrumb, text selected).
            crate::files::chrome::addr_edit(w, true);
        }
        W12FA_FOCUS_SEARCH => {
            // SAFETY: w.search is the edit created in WM_CREATE; called from the UI thread.
            unsafe {
                let _ = SetFocus(Some(w.search));
            }
        }
        W12FA_NEW_WINDOW => fm_new_window(w),
        _ => {}
    }
}

/// Forward the message to the active view's IInputObject.
/// Returns true only when TranslateAcceleratorIO answers S_OK (S_FALSE counts as not handled).
fn fm_translate_view(t: &FmTab, msg: &MSG) -> bool {
    let sv = match fm_current_view(t) {
        Some(sv) => sv,
        None => return false,
    };
    let io: IInputObject = match sv.cast::<IInputObject>() {
        Ok(io) => io,
        Err(_) => return false,
    };
    // SAFETY: io lives for the call; TranslateAcceleratorIO only reads msg.
    let hr = unsafe { (io.vtable().TranslateAcceleratorIO)(io.as_raw(), msg as *const MSG) };
    hr == S_OK
}

/// Window of class EDIT (text box).
fn is_edit_class(h: HWND) -> bool {
    let mut buf = [0u16; 16];
    // SAFETY: local buf; GetClassNameW writes at most buf.len() units.
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())]).eq_ignore_ascii_case("Edit")
}

/// Key vk is down (high bit of GetKeyState).
fn key_down(vk: u16) -> bool {
    // SAFETY: GetKeyState is safe to call from the UI thread.
    unsafe { GetKeyState(vk as i32) < 0 }
}

/// Text of a window (edit), cut at the first NUL.
pub(crate) fn fm_window_text(h: HWND) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: buf lives for the call; GetWindowTextW writes at most buf.len() units.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    let n = (n.max(0) as usize).min(buf.len());
    from_wide(&buf[..n])
}

/// Shortcuts and the address box are intercepted before DispatchMessage.
/// Returns true when the message is handled, so it needs no translation or dispatch.
fn fm_handle_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    // SAFETY: GetAncestor only reads the HWND of the message being processed.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let Ok(mut guard) = rc.try_borrow_mut() else {
        return false;
    };
    let w = &mut *guard;
    let vk = msg.wParam.0 as u32;
    let in_addr = msg.hwnd == w.addr;
    let in_search = msg.hwnd == w.search;
    let in_edit = in_addr || in_search;
    // Other text boxes (in-place rename in the view, dialogs): file shortcuts do not apply.
    let in_text = in_edit || is_edit_class(msg.hwnd);
    let (ctrl, shift, alt) = (key_down(VK_CONTROL.0), key_down(VK_SHIFT.0), key_down(VK_MENU.0));
    let plain = !ctrl && !shift && !alt;

    // Terminal panel: every key goes to the shell, except Ctrl+Shift+` (hide), Ctrl+` (switch focus),
    // Alt+F4 (close the window).
    if !w.term.0.is_null() && msg.hwnd == w.term {
        if vk == 0xC0 && ctrl && shift && !alt {
            crate::files::extras::term_toggle(w);
            return true;
        }
        if vk == 0xC0 && ctrl && !alt {
            crate::files::extras::term_focus_toggle(w);
            return true;
        }
        if vk == 0x73 && alt {
            // SAFETY: posts a close command to this process's frame window.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(w.h),
                    windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND,
                    WPARAM(windows::Win32::UI::WindowsAndMessaging::SC_CLOSE as usize),
                    LPARAM(0),
                );
            }
            return true;
        }
        return false;
    }
    // F6 moves between the sidebar and the file list. The sidebar keeps its own keys, and commands that act on
    // the selected files (Delete, F2, ...) must not run while it has the focus.
    let in_side = !w.sidebar.0.is_null() && msg.hwnd == w.sidebar;
    if vk == 0x75 && plain {
        if in_side {
            if let Some(t) = fm_active(w) {
                fm_focus_view(t);
            }
        } else if w.side_px > 0 {
            crate::files::sidebar::focus(w.sidebar);
        }
        return true;
    }
    if in_side && plain && (crate::files::sidebar::wants_key(vk) || matches!(vk, 0x2E | 0x71)) {
        return !crate::files::sidebar::wants_key(vk);
    }
    // Explorer shortcuts take precedence: F3 search, F4 address bar, Ctrl+D delete, Ctrl+Shift+1..8 layouts,
    // Backspace back. Conflicting Dolphin features moved: terminal Ctrl+Shift+` (Ctrl+` opens it too),
    // split view Ctrl+Shift+S, duplicate Ctrl+Shift+D, rating Alt+0..5.
    if vk == 0xC0 && ctrl && shift && !alt {
        crate::files::extras::term_toggle(w);
        return true;
    }
    // F4 toggles the terminal panel (Dolphin-style); Ctrl+L / Alt+D focus the address bar.
    if vk == 0x73 && plain && !in_text {
        crate::files::extras::term_toggle(w);
        return true;
    }
    if ((vk == 'L' as u32 && ctrl && !shift && !alt) || (vk == 'D' as u32 && alt && !ctrl && !shift)) && !in_text {
        crate::files::chrome::addr_edit(w, true);
        return true;
    }
    // Ctrl+R refreshes the active folder (matching F5).
    if vk == 'R' as u32 && ctrl && !shift && !alt && !in_text {
        fm_nav_refresh(w);
        return true;
    }
    // Ctrl+V routes through fm_run_verb("paste") so aethercopy.exe shows a live progress dialog
    // instead of silent shell paste (falls back to shell paste if clipboard has no files).
    if vk == 'V' as u32 && ctrl && !shift && !alt && !in_text {
        let verb = crate::wide::to_wide_z("paste");
        fm_run_verb(w, true, &verb);
        return true;
    }
    if vk == 0x7A && plain {
        crate::files::viewopts::toggle_fullscreen(w);
        return true;
    }
    if vk == 0xC0 && ctrl && !alt && !shift {
        crate::files::extras::term_focus_toggle(w);
        return true;
    }
    // Dolphin features: Ctrl+Shift+S split view, Shift+F5/F6 copy/move to the other pane, Ctrl+I filter.
    if vk == 'S' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::split::toggle(w);
        return true;
    }
    if (vk == 0x74 || vk == 0x75) && shift && !ctrl && !alt && !in_text {
        crate::files::split::transfer(w, vk == 0x75);
        return true;
    }
    // Ctrl+Shift+D duplicate (Dolphin), F2 with several items = batch rename.
    if vk == 'D' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::ops::duplicate(w);
        return true;
    }
    // Ctrl+B pin to Quick access (Places), Ctrl+Shift+Space check box selection mode.
    // Tab = switch pane in split view; Ctrl+H / Alt+. = hidden files (Dolphin).
    if vk == 0x09 && plain && !in_text && crate::files::split::switch_pane(w) {
        return true;
    }
    if ((vk == 'H' as u32 && ctrl && !shift && !alt) || (vk == 0xBE && alt && !ctrl && !shift)) && !in_text {
        crate::files::ops::toggle_hidden(w);
        return true;
    }
    // Rating Alt+0..5, tags Ctrl+Shift+K, flat view Ctrl+Shift+F, service menu Ctrl+Shift+L.
    if alt && !ctrl && !shift && !in_text && (0x30..=0x35).contains(&vk) {
        crate::files::props::set_rating(w, vk - 0x30);
        return true;
    }
    if vk == 'K' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::props::tags_begin(w);
        return true;
    }
    if vk == 'F' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::flat::start(w);
        return true;
    }
    if vk == 'L' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::services::menu_at_cursor(w);
        return true;
    }
    // Esc in a result view (flat view / search): back to the folder.
    if vk == 0x70 && plain {
        crate::files::extras::ask_guide(w.h);
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && w.tab_drag.is_some() {
        crate::files::bar::fm_cancel_tab_drag(w);
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text && crate::files::picker::cancel() {
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text && crate::files::archive::stop() {
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text {
        if fm_active(w).is_some_and(|t| t.filter.flat.load(std::sync::atomic::Ordering::Relaxed)) {
            fm_search_cancel(w);
            return true;
        }
    }
    if vk == 'B' as u32 && ctrl && !shift && !alt && !in_text {
        crate::files::ops::toggle_pin(w);
        return true;
    }
    if vk == 0x20 && ctrl && shift && !alt && !in_text {
        crate::files::viewopts::toggle_checks(w);
        return true;
    }
    // Del / Shift+Del outside Recycle Bin goes through tracked IFileOperation so Ctrl+Z restores cleanly.
    if vk == 0x2E && !ctrl && !alt && !in_text && !crate::files::extras::in_recycle_bin(w) {
        crate::files::ops::delete_selection(w, shift);
        return true;
    }
    // Single-item F2 inline rename inside DefView is handled by DefView directly.
    if vk == 0x71 && plain && !in_text && w.n_sel <= 1 {
        crate::files::ops::mark_shell_op();
    }
    if vk == 'Z' as u32 && ctrl && !shift && !alt && !in_text {
        // Undo the last file operation (copy, move, rename, delete, new) like Explorer.
        crate::files::extras::undo(w);
        return true;
    }
    if vk == 'A' as u32 && ctrl && !alt && !in_text {
        crate::files::ops::select_all(w, shift);
        return true;
    }
    if vk == 0x71 && plain && !in_text && crate::files::ops::rename_begin(w) {
        return true;
    }
    if vk == 'I' as u32 && ctrl && !shift && !alt {
        // SAFETY: search box owned by this window.
        unsafe {
            let _ = SetFocus(Some(w.search));
        }
        return true;
    }
    // Alt+P preview pane, Alt+Shift+P details pane (as in Explorer).
    if vk == 'P' as u32 && alt && !ctrl {
        crate::files::extras::pane_toggle(w, shift);
        return true;
    }
    // Ctrl+Shift+T: reopen a closed tab (like a browser).
    if vk == 'T' as u32 && ctrl && shift && !alt {
        crate::files::bar::fm_reopen_closed_tab(w);
        return true;
    }
    // Ctrl+Shift+C: copy the path (Explorer "Copy as path").
    if vk == 'C' as u32 && ctrl && shift && !alt && !in_edit {
        crate::files::extras::copy_path(w);
        return true;
    }

    if in_addr && vk == VK_RETURN.0 as u32 && crate::files::ops::rename_pending(w) {
        let text = fm_window_text(w.addr);
        crate::files::ops::rename_apply(w, &text);
        fm_refresh_chrome(w);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
        return true;
    }
    if in_addr && vk == VK_RETURN.0 as u32 {
        let text = fm_window_text(w.addr);
        // Location first; if it is not a location, run it as a command (cmd, alacritty, ...) like Explorer.
        if fm_navigate_to(w, &text, false) || crate::files::app::fm_address_run(w, &text) {
            if let Some(t) = fm_active(w) {
                fm_focus_view(t);
            }
        }
        return true;
    }
    if in_addr && vk == VK_ESCAPE.0 as u32 {
        crate::files::ops::rename_cancel(w);
        fm_refresh_chrome(w);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
        return true;
    }
    if in_search && vk == VK_RETURN.0 as u32 {
        let text = fm_window_text(w.search);
        if text.is_empty() {
            fm_search_cancel(w);
        } else {
            fm_search_start(w, &text);
        }
        return true;
    }
    if in_search && vk == VK_ESCAPE.0 as u32 {
        fm_search_cancel(w);
        return true;
    }
    let mut tab_n: i32 = -1;
    let cmd = w12_fm_accel(
        vk,
        key_down(VK_CONTROL.0),
        key_down(VK_SHIFT.0),
        key_down(VK_MENU.0),
        // Any text box (address, search, in-place rename): Backspace edits text instead of going Back.
        in_text,
        Some(&mut tab_n),
    );
    if cmd != W12FA_NONE {
        fm_command(w, cmd, tab_n);
        return true;
    }
    if in_edit {
        return false;
    }
    if in_side {
        return false;
    }
    if vk == VK_RETURN.0 as u32 && !key_down(VK_CONTROL.0) && !key_down(VK_SHIFT.0) && !key_down(VK_MENU.0) && !in_text {
        let frame_h = w.h;
        drop(guard);
        if crate::files::ctxmenu::try_activate_selected_file(frame_h, false) {
            return true;
        }
        return false;
    }
    match fm_active(w) {
        Some(t) => fm_translate_view(t, msg),
        None => false,
    }
}

/// Mouse side buttons (XBUTTON1 = Back, XBUTTON2 = Forward) anywhere in the window, like Explorer.
/// Handled in the message pump because the messages go to child windows (DefView, navigation tree) that do not forward them.
fn fm_handle_xbutton(msg: &MSG) -> bool {
    const WM_XBUTTONDOWN: u32 = 0x020B;
    const WM_XBUTTONUP: u32 = 0x020C;
    const WM_XBUTTONDBLCLK: u32 = 0x020D;
    const WM_NCXBUTTONDOWN: u32 = 0x00AB;
    const WM_NCXBUTTONUP: u32 = 0x00AC;
    const WM_NCXBUTTONDBLCLK: u32 = 0x00AD;
    let m = msg.message;
    if !matches!(m, WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK | WM_NCXBUTTONDOWN | WM_NCXBUTTONUP | WM_NCXBUTTONDBLCLK) {
        return false;
    }
    // SAFETY: GetAncestor only reads the HWND of the message being processed.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let Ok(mut guard) = rc.try_borrow_mut() else {
        return false;
    };
    let w = &mut *guard;
    if m == WM_XBUTTONUP || m == WM_NCXBUTTONUP {
        match (msg.wParam.0 >> 16) & 0xFFFF {
            1 => crate::files::bar::fm_hist_go(w, -1),
            2 => crate::files::bar::fm_hist_go(w, 1),
            _ => return false,
        }
    }
    true
}

/// Intercept file double-clicks inside `IExplorerBrowser`'s `SHELLDLL_DefView` / `DirectUIHWND`
/// at the message-pump level. On Windows 11, `DirectUIHWND` (`UIItemsView`) often detects double-clicks
/// from two consecutive `WM_LBUTTONDOWN` events (without `CS_DBLCLKS` / `WM_LBUTTONDBLCLK`) and invokes
/// `ShellExecute` directly — which triggers broken `OpenWith.exe -Embedding` when a file type has
/// multiple `OpenWithProgids` and no `UserChoice` (e.g. `.csv` with Excel + editors). Catching both
/// `WM_LBUTTONDBLCLK` and a rapid second `WM_LBUTTONDOWN` routes all file opens through `openwith::activate_file`
/// and swallows the paired `WM_LBUTTONUP` so `DirectUIHWND` never double-launches.
fn fm_handle_item_dblclk(msg: &MSG) -> bool {
    use std::cell::Cell;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetDoubleClickTime};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXDOUBLECLK, SM_CXDRAG, SM_CYDOUBLECLK, SM_CYDRAG, WM_LBUTTONDBLCLK,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    };

    thread_local! {
        static LAST_CLICK: Cell<(isize, i32, i32, u64)> = const { Cell::new((0, 0, 0, 0)) };
        static SWALLOW_UP: Cell<(isize, u64)> = const { Cell::new((0, 0)) };
    }

    let m = msg.message;
    if m == WM_MOUSEMOVE {
        // Cancel any pending double-click candidate as soon as the user starts a drag/marquee selection.
        let (prev_h, prev_x, prev_y, _) = LAST_CLICK.get();
        if prev_h != 0 {
            let drag_x = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4);
            let drag_y = unsafe { GetSystemMetrics(SM_CYDRAG) }.max(4);
            if (msg.pt.x - prev_x).abs() > drag_x || (msg.pt.y - prev_y).abs() > drag_y {
                LAST_CLICK.set((0, 0, 0, 0));
            }
        }
        return false;
    }
    if !matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP) {
        return false;
    }
    let hwnd_raw = msg.hwnd.0 as isize;
    let now = unsafe { GetTickCount64() };

    if m == WM_LBUTTONUP {
        let (sw_h, sw_t) = SWALLOW_UP.get();
        if sw_h == hwnd_raw && now.saturating_sub(sw_t) <= 600 {
            SWALLOW_UP.set((0, 0));
            return true;
        }
        return false;
    }

    // Never intercept while a window holds mouse capture (active drag/marquee/scrollbar).
    if !unsafe { GetCapture() }.0.is_null() {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }

    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if fm_win_rc(root).is_none() || !crate::files::ctxmenu::is_in_shell_item_view(msg.hwnd, root) {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }
    if key_down(VK_CONTROL.0) || key_down(VK_SHIFT.0) || key_down(VK_MENU.0) {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }

    let pt = msg.pt;
    let dbl_ms = (unsafe { GetDoubleClickTime() } as u64).clamp(200, 1200);
    let max_dx = (unsafe { GetSystemMetrics(SM_CXDOUBLECLK) } / 2).max(4);
    let max_dy = (unsafe { GetSystemMetrics(SM_CYDOUBLECLK) } / 2).max(4);

    let (prev_h, prev_x, prev_y, prev_t) = LAST_CLICK.get();
    let is_second_click = m == WM_LBUTTONDBLCLK
        || (m == WM_LBUTTONDOWN
            && prev_h == hwnd_raw
            && now.saturating_sub(prev_t) <= dbl_ms
            && (pt.x - prev_x).abs() <= max_dx
            && (pt.y - prev_y).abs() <= max_dy);

    if !is_second_click {
        LAST_CLICK.set((hwnd_raw, pt.x, pt.y, now));
        return false;
    }

    LAST_CLICK.set((0, 0, 0, 0));
    if crate::files::ctxmenu::try_activate_selected_file(root, true) {
        SWALLOW_UP.set((hwnd_raw, now));
        return true;
    }
    false
}

/// The main message pump. Stops when GetMessageW returns <= 0.
fn fm_run_loop() {
    // SAFETY: MSG is a POD struct; zeroed before GetMessageW uses it.
    use windows::Win32::UI::WindowsAndMessaging::{
        MsgWaitForMultipleObjectsEx, PeekMessageW, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
    };
    let mut msg: MSG = unsafe { zeroed() };
    // Besides messages, also wait on the folder watch handles (watch.rs) so deleted/created files show up immediately.
    loop {
        let hs = crate::files::watch::sync();
        // SAFETY: hs lives for the call; no timeout (INFINITE).
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&hs), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r.0 == u32::MAX {
            // WAIT_FAILED (invalid handle): do not spin the CPU; just wait for the next message.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::WaitMessage() };
        }
        let i = r.0 as usize;
        if i < hs.len() {
            crate::files::watch::fired(hs[i]);
            continue;
        }
        // SAFETY: msg is a local buffer that lives for the call.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            sideways(&mut msg);
            crate::files::split::route_mouse(&msg);
            if matches!(
                msg.message,
                windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL
                    | windows::Win32::UI::WindowsAndMessaging::WM_MOUSEHWHEEL
            ) {
                if route_wheel(&mut msg) {
                    continue;
                }
            }
            if fm_handle_item_dblclk(&msg) || fm_handle_xbutton(&msg) || fm_handle_key(&msg) {
                continue;
            }
            // SAFETY: msg holds the message just taken by PeekMessageW.
            unsafe {
                let _ = TranslateMessage(&msg);
                let t0 = std::time::Instant::now();
                let _ = DispatchMessageW(&msg);
                crate::log::note_stall(t0.elapsed(), msg.hwnd, msg.message, msg.wParam.0);
            }
        }
    }
}

/// Parse "[/select,]<path>" then open a window. No path = restore session or Home.
pub(crate) fn fm_open_from_command_line(cmd: &str) -> bool {
    let mut buf = [0u16; 1024];
    let mut sel = false;
    let n = w12_fm_parse_args(Some(cmd), &mut buf, Some(&mut sel));
    if n > 0 {
        let path = from_wide(&buf);
        return fm_open(Some(path.as_str()), sel).is_some();
    }
    let saved = crate::files::tags::load_session();
    let first = saved.first().map(|s| s.as_str());
    let Some(hwnd) = fm_open(first, false) else {
        return false;
    };
    if saved.len() > 1 {
        for p in saved.iter().skip(1).take(6) {
            let p_clone = p.clone();
            crate::files::app::fm_with_win(hwnd, |w| {
                fm_new_tab(w);
                crate::files::app::fm_navigate_to(w, &p_clone, false);
            });
        }
    }
    true
}

/// Whether the `explorer.exe` process is running (process snapshot).
/// AetherRS registers its own `Shell_TrayWnd` class, so that window does not mean that Explorer runs.
pub(crate) fn explorer_process_running() -> bool {
    process_running("explorer.exe")
}

/// Whether a process named `exe` (case-insensitive) is running.
pub fn process_running(exe: &str) -> bool {
    // SAFETY: the process snapshot is created, read, and closed in this function.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut pe: PROCESSENTRY32W = unsafe { zeroed() };
    pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
    while ok {
        if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe) {
            found = true;
            break;
        }
        ok = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
    found
}

/// The browser failed to initialize, the path is opened via explorer.exe.
/// Only calls explorer.exe when Explorer is already running; otherwise it does not start Explorer.
fn fm_fallback_explorer(cmd: &str) {
    if !explorer_process_running() {
        // The AetherRS shell runs without Explorer: the fallback cannot be used. Tell the user, do not fail silently.
        let text = to_wide_z(
            "File Explorer can't open that location. The built-in Windows File Explorer is not running, so its fallback is not used.",
        );
        let caption = to_wide_z("File Explorer");
        // SAFETY: text and caption are NUL-terminated and live for the call.
        let _ = unsafe {
            crate::lang::MessageBoxW(None, pcw(&text), pcw(&caption), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST)
        };
        return;
    }
    let mut buf = [0u16; 1024];
    let mut sel = false;
    let _ = w12_fm_parse_args(Some(cmd), &mut buf, Some(&mut sel));
    let path_str = from_wide(&buf);
    let mut out = [0u16; 1100];
    let ok = w12_fm_explorer_args(Some(path_str.as_str()), sel, &mut out);
    let args = if ok { from_wide(&out) } else { String::new() };
    let verb = to_wide_z("open");
    let file = to_wide_z("explorer.exe");
    let args_z = to_wide_z(&args);
    let args_ptr = if args.is_empty() { PCWSTR::null() } else { pcw(&args_z) };
    // SAFETY: all UTF-16 buffers (NUL-terminated) live until ShellExecuteW finishes.
    unsafe {
        let _ = ShellExecuteW(None, pcw(&verb), pcw(&file), args_ptr, PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// UTF-16 units of this process's command line (GetCommandLineW), including the final NUL.
fn command_line_units() -> &'static [u16] {
    // SAFETY: GetCommandLineW returns a process buffer that lives as long as the process.
    let p = unsafe { windows::Win32::System::Environment::GetCommandLineW() }.0;
    if p.is_null() {
        return &[0u16];
    }
    let mut n = 0usize;
    loop {
        // SAFETY: the command line string is NUL-terminated; reading stops at the first NUL.
        let c = unsafe { *p.add(n) };
        if c == 0 {
            break;
        }
        n += 1;
    }
    // SAFETY: n+1 units (including the NUL) lie within the same buffer.
    unsafe { from_raw_parts(p, n + 1) }
}

/// This process was started with `--separate`: it must not replace the saved session.
pub(crate) static SEPARATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// wWinMain: the file manager entry point. Returns the process exit code.
pub fn fm_main() -> i32 {
    // SAFETY: called once at process start, before any window is created.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // One taskbar group with File Explorer (AetherRS and Windows): same app ID as Explorer.
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::w!(
            "Microsoft.Windows.Explorer"
        ));
    }
    let mut args = std::env::args_os().skip(1);
    let first_arg = args.next().and_then(|a| a.into_string().ok());
    // Per-user COM out-of-proc `Execute Unknown` (`OpenWith`) server for `AetherRS only` mode:
    // handles `ShellExecuteExW` fallthrough from ANY terminal (CMD, PowerShell, pwsh, Nushell, Git Bash)
    // or external app (Chrome, VS Code, Discord, etc.) with the exact IShellItemArray file path.
    if first_arg.as_deref() == Some("--openwith-server") {
        return crate::files::openwith::run_execute_unknown_server();
    }
    // Standalone universal file activation mode (used by desktop icons & shell opens in AetherRS-only mode so
    // files like .csv, .jpg, .png never loop into Windows's broken OpenWith.exe without Explorer):
    // `aetherfiles.exe --open "<path>"`.
    if first_arg.as_deref() == Some("--open") {
        let rest: Vec<String> = args.filter_map(|a| a.into_string().ok()).collect();
        let mut p = crate::files::openwith::normalize_openwith_target(rest.first().map_or("", String::as_str));
        if !p.is_file() && rest.len() > 1 {
            let joined = crate::files::openwith::normalize_openwith_target(&rest.join(" "));
            if joined.is_file() {
                p = joined;
            }
        }
        if p.is_file() {
            let _ = unsafe { OleInitialize(None) };
            let handled = crate::files::openwith::activate_file(HWND::default(), &p);
            if !handled {
                let verb = to_wide_z("open");
                let file_w = to_wide_z(&p.to_string_lossy());
                let dir_w = p.parent().map(|d| to_wide_z(&d.to_string_lossy()));
                let _ = unsafe {
                    ShellExecuteW(
                        None,
                        pcw(&verb),
                        pcw(&file_w),
                        PCWSTR::null(),
                        dir_w.as_ref().map_or(PCWSTR::null(), |v| pcw(v)),
                        SW_SHOWNORMAL,
                    )
                };
            }
            unsafe { OleUninitialize() };
        }
        return 0;
    }
    // Standalone centered "Open with" dialog mode:
    // - `--openwith [path|protocol]`: used by `Undecided\shell\open`, `Unknown\shell\*`, `AllProtocols`,
    //   and OS fallbacks; honors the user's saved AetherRS "Always" default first (even when Windows 11 UCPD
    //   blocks UserChoice), showing the picker only if no saved user default exists or it fails to launch.
    // - `--openwith-pick [path]`: explicit "Open with..." menu click; ALWAYS shows the picker.
    // - `--openwith-empty [path|protocol]`: file-less Open With fallback.
    if matches!(first_arg.as_deref(), Some("--openwith" | "--openwith-pick" | "--openwith-empty")) {
        let force_pick = first_arg.as_deref() == Some("--openwith-pick");
        let mut force_empty = first_arg.as_deref() == Some("--openwith-empty");
        let rest: Vec<String> = args.filter_map(|a| a.into_string().ok()).collect();
        let mut p = crate::files::openwith::normalize_openwith_target(rest.first().map_or("", String::as_str));
        if !p.is_file() && rest.len() > 1 {
            let joined = crate::files::openwith::normalize_openwith_target(&rest.join(" "));
            if joined.is_file() {
                p = joined;
            }
        }
        let is_real_file = p.is_file();
        if !is_real_file {
            force_empty = true;
            // Windows can start Open With several times for one request; never stack a second
            // file-less dialog on top of the first (closing one would just reveal the next).
            if crate::files::openwith::focus_existing_dialog() {
                return 0;
            }
        }
        let _ = unsafe { OleInitialize(None) };
        if is_real_file && !force_pick && !force_empty && crate::files::openwith::open_with_user_default(HWND::default(), &p) {
            unsafe { OleUninitialize() };
            return 0;
        }
        let pdo = is_real_file.then(|| crate::files::openwith::data_object_for_path(&p)).flatten();
        crate::files::openwith::show_dialog_opts(HWND::default(), &p, pdo, force_empty);
        unsafe { OleUninitialize() };
        return 0;
    }
    // `--pick <window>`: stand in for another app's Open dialog, in a process of its own.
    let pick = if first_arg.as_deref() == Some("--pick") {
        let arg = args.next().and_then(|a| a.into_string().ok()).unwrap_or_default();
        match crate::files::picker::begin(&arg) {
            Some(folder) => Some(folder),
            None => return 1,
        }
    } else {
        None
    };
    // `--separate <path>`: a window in its own process that leaves the saved tabs alone (used for previews).
    let separate = if first_arg.as_deref() == Some("--separate") {
        SEPARATE.store(true, std::sync::atomic::Ordering::Relaxed);
        args.next().and_then(|a| a.into_string().ok())
    } else {
        None
    };
    let own_process = pick.is_some() || separate.is_some();
    crate::files::extras::pane_settings_load();
    let icc = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES,
    };
    // SAFETY: icc lives for the call.
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }

    let frame_cls = to_wide_z(CLASS_FRAME);
    let msg_cls = to_wide_z(&crate::agent::link::files_class());
    let mutex_name = to_wide_z(MUTEX_NAME);
    let empty = to_wide_z("");

    // SAFETY: mutex_name lives until the end of the function.
    let created = if own_process {
        Err(windows::core::Error::empty())
    } else {
        unsafe { CreateMutexW(None, false, pcw(&mutex_name)) }
    };
    // SAFETY: GetLastError is read right after CreateMutexW, with no other API call in between.
    let already = created.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex: Option<HANDLE> = created.ok();

    if already {
        // Second instance: send the command line (including the NUL) to the first instance, then exit.
        let units = command_line_units();
        // SAFETY: msg_cls lives for the call.
        let other = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, pcw(&msg_cls), PCWSTR::null()) }
            .ok()
            .filter(|h| !h.0.is_null());
        if let Some(target) = other {
            let cds = COPYDATASTRUCT {
                dwData: COPY_TAG,
                cbData: (units.len() * size_of::<u16>()) as u32,
                lpData: units.as_ptr() as *mut c_void,
            };
            // SAFETY: cds and units live while SendMessageW (synchronous) runs.
            unsafe {
                let _ = SendMessageW(
                    target,
                    WM_COPYDATA,
                    Some(WPARAM(0)),
                    Some(LPARAM(&cds as *const COPYDATASTRUCT as isize)),
                );
            }
        }
        if let Some(h) = mutex {
            // SAFETY: h is the mutex handle created above.
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return 0;
    }

    // SAFETY: OleInitialize is paired with OleUninitialize at the end of the function.
    unsafe {
        let _ = OleInitialize(None);
    }
    // O1: Initialize Windows' system icon cache once so `.exe`/`.msi` icons stay fast without explorer.exe.
    crate::files::icon_pipeline::init_shell_icon_cache();
    let inst = fm_hinstance();

    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut fc: WNDCLASSEXW = unsafe { zeroed() };
    fc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    fc.style = CS_DBLCLKS;
    fc.lpfnWndProc = Some(fm_wnd_proc);
    fc.hInstance = inst;
    let (big_icon, small_icon) = crate::app_frame::load_app_icons();
    fc.hIcon = big_icon;
    fc.hIconSm = small_icon;
    // SAFETY: IDC_ARROW is a system cursor; LoadCursorW does not use our buffers.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        fc.hCursor = cur;
    }
    // Null class brush so Windows never paints white COLOR_BTNFACE strips when resizing horizontally.
    fc.hbrBackground = HBRUSH(null_mut());
    fc.lpszClassName = pcw(&frame_cls);

    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut mc: WNDCLASSEXW = unsafe { zeroed() };
    mc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    mc.lpfnWndProc = Some(fm_msg_proc);
    mc.hInstance = inst;
    mc.lpszClassName = pcw(&msg_cls);

    // SAFETY: both structs and the class name buffer live for the call.
    unsafe {
        let _ = RegisterClassExW(&fc);
        let _ = RegisterClassExW(&mc);
    }
    // SAFETY: the message class name is already registered; the buffer lives for the call.
    // The picker has none, so folders opened meanwhile still go to the real File Explorer.
    let msg_wnd = if own_process && !crate::agent::link::testing() { None } else { unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&msg_cls),
            pcw(&empty),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst),
            None,
        )
    }
    .ok()
    .filter(|h| !h.0.is_null()) };

    let cmd = from_wide(command_line_units());
    if let Some(folder) = &pick {
        match fm_open(Some(folder.as_str()), false) {
            Some(h) => {
                crate::files::picker::attach(h);
                crate::files::app::fm_with_win(h, |w| crate::files::app::fm_layout(w));
                fm_run_loop();
            }
            None => return 1,
        }
    } else if let Some(path) = &separate {
        // A file opens its folder with the file selected.
        let Some(h) = fm_open(Some(path.as_str()), std::path::Path::new(path).is_file()) else {
            return 1;
        };
        // `--split`: start in split view.
        let extra = args.next().and_then(|a| a.into_string().ok()).unwrap_or_default();
        if extra == "--split" {
            crate::files::app::fm_with_win(h, crate::files::split::toggle);
        } else if let Some(q) = extra.strip_prefix("--search=") {
            crate::files::app::fm_with_win(h, |w| {
                // The folder is still loading, so name it as the place to search.
                if let Some(t) = fm_active(w) {
                    t.filter.flat.store(true, std::sync::atomic::Ordering::Relaxed);
                    if let Ok(mut r) = t.filter.root.lock() {
                        *r = path.clone();
                    }
                }
                if q.is_empty() {
                    crate::files::flat::start(w)
                } else {
                    fm_search_start(w, q)
                }
            });
        }
        fm_run_loop();
    } else if fm_open_from_command_line(&cmd) {
        fm_run_loop();
    } else {
        fm_fallback_explorer(&cmd);
    }

    if let Some(h) = msg_wnd {
        // SAFETY: h is the message window created above.
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    // SAFETY: pairs with the OleInitialize above.
    unsafe {
        OleUninitialize();
    }
    if let Some(h) = mutex {
        // SAFETY: h is the mutex handle created above.
        unsafe {
            let _ = CloseHandle(h);
        }
    }
    0
}

/// Shift and the wheel scroll to the side: the list gets what a wheel that tilts would send.
fn sideways(msg: &mut windows::Win32::UI::WindowsAndMessaging::MSG) {
    use windows::Win32::UI::WindowsAndMessaging::{WM_MOUSEHWHEEL, WM_MOUSEWHEEL};
    const SHIFT: usize = 4;
    const CONTROL: usize = 8;
    if msg.message != WM_MOUSEWHEEL || msg.wParam.0 & (SHIFT | CONTROL) != SHIFT {
        return;
    }
    let delta = (msg.wParam.0 >> 16) as u16 as i16;
    msg.message = WM_MOUSEHWHEEL;
    // Wheel down goes right, which is a positive tilt.
    msg.wParam.0 = ((delta.saturating_neg() as u16 as usize) << 16) | (msg.wParam.0 & 0xFFFF & !SHIFT);
}

/// Route vertical and horizontal mouse-wheel messages to the pane actually under the pointer
/// (sidebar, Details pane, F4 terminal, or hovered file list / split pane), and translate
/// horizontal wheel events for SysListView32 views that ignore raw WM_MOUSEHWHEEL.
fn route_wheel(msg: &mut windows::Win32::UI::WindowsAndMessaging::MSG) -> bool {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowRect, IsChild, IsWindowVisible, WindowFromPoint, WM_MOUSEHWHEEL,
    };
    let pt = POINT {
        x: (msg.lParam.0 & 0xFFFF) as i16 as i32,
        y: ((msg.lParam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    let contains = |h: HWND| -> bool {
        if h.0.is_null() || !unsafe { IsWindowVisible(h) }.as_bool() {
            return false;
        }
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.is_ok()
            && pt.x >= r.left
            && pt.x < r.right
            && pt.y >= r.top
            && pt.y < r.bottom
    };

    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let (sidebar, details, term) = {
        let Ok(guard) = rc.try_borrow() else {
            return false;
        };
        (
            guard.sidebar,
            guard.details_pane,
            if guard.term_on { guard.term } else { HWND::default() },
        )
    };

    // 1. F4 terminal pane
    if contains(term) && msg.hwnd != term {
        let _ = unsafe { SendMessageW(term, msg.message, Some(msg.wParam), Some(msg.lParam)) };
        return true;
    }
    // 2. Sidebar tree pane
    if contains(sidebar) && msg.hwnd != sidebar {
        let _ = unsafe { SendMessageW(sidebar, msg.message, Some(msg.wParam), Some(msg.lParam)) };
        return true;
    }
    // 3. Details pane (let a visible COM preview child receive wheel events directly)
    if contains(details) {
        let under = unsafe { WindowFromPoint(pt) };
        let in_com_child = !under.0.is_null() && under != details && unsafe { IsChild(details, under) }.as_bool();
        if in_com_child {
            msg.hwnd = under;
            return false;
        }
        if msg.hwnd != details {
            let _ = unsafe { SendMessageW(details, msg.message, Some(msg.wParam), Some(msg.lParam)) };
            return true;
        }
        return false;
    }

    // 4. Horizontal wheel over the file list / split pane: retarget to window under cursor.
    if msg.message == WM_MOUSEHWHEEL {
        let under = unsafe { WindowFromPoint(pt) };
        if !under.0.is_null() && (under == root || unsafe { IsChild(root, under) }.as_bool()) {
            msg.hwnd = under;
            let mut cls = [0u16; 64];
            let n = unsafe { GetClassNameW(under, &mut cls) } as usize;
            if n > 0 && from_wide(&cls[..n]).eq_ignore_ascii_case("SysListView32") {
                const LVM_SCROLL: u32 = 0x1014;
                let delta = ((msg.wParam.0 >> 16) & 0xFFFF) as i16 as f32;
                let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(under) }.max(96) as f32;
                let step = (delta / 120.0 * (48.0 * dpi / 96.0)).round() as isize;
                if step != 0 {
                    let _ = unsafe { SendMessageW(under, LVM_SCROLL, Some(WPARAM(step as usize)), Some(LPARAM(0))) };
                    return true;
                }
            }
        }
    }
    false
}
