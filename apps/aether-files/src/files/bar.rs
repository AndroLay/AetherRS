//! The title bar with tabs, the command bar, history, sorting and shell verbs.
//! Deviation: GetPrivateProfileStringW via kernel32 FFI (the Win32_System_WindowsProgramming feature is now enabled, the declaration stays local).

use std::ffi::c_void;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush,
    DeleteObject, InvalidateRect, HDC, HGDIOBJ, };
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TTTOOLINFOW, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TOOLTIPS_CLASSW, WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, CreateWindowExW, SetTimer, CW_USEDEFAULT, WINDOW_STYLE,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WS_EX_TOPMOST, WS_POPUP,
};

use crate::files::nav::browse::{fm_hist_go, fm_nav_up};
use crate::files::nav::refresh::{fm_nav_refresh, fm_refresh_chrome, fm_refresh_selection};
use crate::files::nav::tabs::{
    fm_activate_tab, fm_close_tab, fm_move_tab, fm_new_tab, fm_new_tab_at, fm_no_hit,
    fm_start_tab_anim,
};
use crate::files::win::{fm_active, fm_rgb};
use crate::files::state::{
    FmHit, FmWin, FM_HIT_ADDR, FM_HIT_CHEV, FM_HIT_CMD, FM_HIT_CRUMB, FM_HIT_SPLIT, FM_HIT_TERMBTN, FM_HIT_NAV, FM_HIT_NONE, FM_HIT_VIEWBTN, FM_HIT_ZOOM, FM_HIT_FIND,
    FM_HIT_PLUS, FM_HIT_TAB, FM_HIT_TABCLOSE, FM_TIMER_SEL, FM_TOOL_ID,
    };
use crate::fm_logic::{
    w12_fm_palette_for,
    w12_fm_cmd_enabled, w12_hist_can_back, w12_hist_can_forward, w12_tabs_move, W12FC_COPY, W12FC_COUNT, W12FC_CUT, W12FC_DELETE,
    W12FC_NEWFOLDER, W12FC_PASTE, W12FC_RENAME, W12FC_SORT, W12FC_VIEW,
};
use crate::files::chrome;
use crate::wide::to_wide;
use crate::files::view::theme::{fm_dark_shell, read_fm_dark};
use crate::files::nav::browse;
use crate::files::commands::fm_run_verb;
use crate::files::menus::tab::fm_tab_menu;
use crate::files::menus::view::{fm_apply_view, fm_sort_menu, fm_view_menu};

// ---- utilities ----

// ---- part 2: action, paint, and mouse functions ----

// ---- tab context menu ----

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
                crate::files::menus::crumbs::chevron_menu(w, hit.index, r);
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
        crate::files::menus::more::more_menu(w, r);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
        return;
    }
    if c == chrome::CMD_TAGS {
        let r = chrome::cmd_rect(w, c as usize);
        crate::files::menus::tags::tags_menu(w, r);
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
                crate::files::menus::more::recycle_menu(w, r);
            } else {
                crate::files::menus::new::new_menu(w, r);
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
