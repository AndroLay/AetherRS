//! The hidden message window, the windows of the views, and the tasks that arrive for them.

use std::sync::atomic::Ordering;
use std::time::Instant;
use windows::Win32::Graphics::Dwm::DwmUnregisterThumbnail;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::drawing::release_mem;
use aether_shell_rt::ids::{WM_W12_SHELLKEY, WM_W12_TASK, WM_W12_WALL};
use aether_shell_rt::prefs::{ALT_ANIM, ALT_STYLE};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::{HI, MSG, trim_soon};
use aether_shell_rt::window_identity::is_task_window;
use crate::switcher_logic as alt;
use crate::features::task_requests::{
    TK_DESK_CLOSE, TK_DESK_GO, TK_DESK_NEW, TK_GEST_DOWN, TK_GEST_UP, TK_MOVE_WIN, TK_MSG, TK_SW_CANCEL, TK_SW_COMMIT,
    TK_SW_STEP, TK_TASKVIEW, TK_VD_MOVE_TO, VD_MAX,
};
use crate::features::wallpaper::WALL_GEN;
use crate::tasks_logic::{
    W12AT_CANCEL, W12AT_COMMIT, W12AT_DOWN, W12AT_PASS, W12AT_STEP_BACK, W12AT_STEP_FWD, W12AT_UP, W12AltTab,
    W12WK_DESK_CLOSE, W12WK_DESK_NEW, W12WK_DESK_NEXT, W12WK_DESK_PREV, W12WK_MOVE_NEXT, W12WK_MOVE_PREV, W12WK_NONE,
    W12WK_TASKVIEW, w12_alt_tab_key, w12_is_alt_vk, w12_vd_step, w12_win_task_key,
};
use super::accessibility::ov_wm_getobject;
use super::alttab::{
    SW_VSTEP_DOWN, SW_VSTEP_UP, TKT_SWFADE, TKT_SWGLIDE, TKT_SWOUT, sw_boost_set, sw_commit, sw_fade_tick,
    sw_glide_tick, sw_leave, sw_out_tick, sw_show, sw_step, sw_vstep,
};
use super::draw::{ov_null, ov_render};
use super::icons_blur::sw_blur_drop;
use super::input::{ov_mouse, tv_key};
use super::state::{OV_NONE, OV_SWITCH, OV_TV, TKT_FOCUS, TKT_HUD, TKT_SWSHOW, TKT_TVREBUILD, lists, ov};
use super::taskview::{TKT_TVANIM, tv_anim_kick, tv_anim_tick, tv_close, tv_is_open, tv_open, tv_relayout, tv_toggle};
use super::thumbs::{ov_unthumb, tv_sync_thumbs};

/// an overlay window (WS_POPUP) as large as the overlay's area.
pub(super) fn ov_make_wnd(ex: WINDOW_EX_STYLE) -> HWND {
    let rc = ov().rc.get();
    unsafe {
        CreateWindowExW(
            ex | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("AetherRSTasks"),
            w!(""),
            WS_POPUP,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default()
}

/// closes Alt+Tab / Task View and frees everything it used.
pub(super) fn ov_close() {
    let tk = TK_MSG.get();
    if !tk.0.is_null() {
        unsafe {
            let _ = KillTimer(Some(tk), TKT_SWSHOW as usize);
            aether_core::anim::beat_end(tk, TKT_SWFADE as usize);
            aether_core::anim::beat_end(tk, TKT_SWGLIDE as usize);
            let _ = KillTimer(Some(tk), TKT_TVREBUILD as usize);
            aether_core::anim::beat_end(tk, TKT_TVANIM as usize);
        }
    }
    ov().fade_t0.set(None);
    ov().phase.set(0);
    ov().rename_desk.set(-1);
    ov().anim_t0.set(None);
    ov().anim_p.set(1.0);
    ov().close_to.set(None);
    ov().slide_t0.set(None);
    ov().slide_dir.set(0);
    sw_boost_set(false);
    ov().alpha.set(255);
    ov().enter.set(1.0);
    ov().roll.set(None);
    ov().glide.set(None);
    sw_blur_drop();
    crate::features::wallpaper::desk_picture::cards_drop();
    if ov().mode.get() == OV_NONE {
        return;
    }
    // Icon and list panels fade out; panels with live previews leave at once, because Windows draws those previews.
    let fades = ov().mode.get() == OV_SWITCH
        && ov().shown.get()
        && matches!(ALT_STYLE.get(), alt::STYLE_ICONS | alt::STYLE_LIST)
        && ALT_ANIM.get() != alt::ANIM_NONE
        && aether_core::anim::is_enabled();
    ov_unthumb();
    let bgth = ov().bg_thumb.get();
    if bgth != 0 {
        let _ = unsafe { DwmUnregisterThumbnail(bgth) };
        ov().bg_thumb.set(0);
    }
    ov().mode.set(OV_NONE);
    lists().items.borrow_mut().clear();
    lists().members.borrow_mut().clear();
    ov().shown.set(false);
    ov().track.set(false);
    ov().hot.set(-1);
    ov().desk_hot.set(-1);
    ov().drag_item.set(-1);
    ov().drag_on.set(false);
    let ws = [ov().th.get(), ov().ui.get(), ov().bg.get()];
    ov().th.set(ov_null());
    ov().ui.set(ov_null());
    ov().bg.set(ov_null());
    let keep = if fades { ws[1] } else { ov_null() };
    sw_leave(keep);
    for w in ws {
        if !w.0.is_null() && w != keep {
            let _ = unsafe { DestroyWindow(w) };
        }
    }
    release_mem(); // the DIB as large as the screen isn't kept; the dock makes its small one again when it draws
    trim_soon();
}

/// task messages (WM_W12_TASK), handled on the UI thread.
fn tk_task(k: i32, lp: isize) {
    match k {
        TK_SW_STEP if lp == SW_VSTEP_UP => sw_vstep(false),
        TK_SW_STEP if lp == SW_VSTEP_DOWN => sw_vstep(true),
        TK_SW_STEP => sw_step(if lp > 0 { 1 } else { -1 }, lp == 1 || lp == -1),
        TK_SW_COMMIT => sw_commit(lp as usize),
        TK_SW_CANCEL => {
            if ov().mode.get() == OV_SWITCH {
                ov_close();
            }
        }
        TK_TASKVIEW => {
            if lp == 0 {
                tv_toggle();
            } else if lp == 1 {
                tv_open();
            } else if tv_is_open() {
                if lp == TV_DRAW {
                    ov_render();
                } else {
                    tv_close(None);
                }
            }
        }
        TK_DESK_GO => {
            let old_d = super::desktops::vd_current();
            let n = w12_vd_step(old_d, super::desktops::vd_count(), lp as i32);
            if tv_is_open() {
                if n != old_d {
                    super::desktops::vd_go(n, false);
                    if aether_core::anim::is_enabled() {
                        ov().slide_dir.set(if n > old_d { 1 } else { -1 });
                        ov().slide_t0.set(Some(Instant::now()));
                    }
                    tv_relayout();
                    if aether_core::anim::is_enabled() {
                        tv_anim_kick();
                    }
                }
            } else if n != old_d {
                super::desktops::vd_go(n, true);
            } else {
                super::desktop_hud::vd_hud();
            }
        }
        TK_DESK_NEW => {
            if tv_is_open() {
                super::desktops::vd_new(false);
                tv_relayout();
            } else {
                super::desktops::vd_new(true);
            }
        }
        TK_DESK_CLOSE => {
            if super::desktops::vd_count() > 1 {
                super::desktops::vd_close(super::desktops::vd_current());
                if tv_is_open() {
                    tv_relayout();
                }
            }
        }
        TK_MOVE_WIN => {
            let fg = unsafe { GetForegroundWindow() };
            if fg.0.is_null() || !is_task_window(fg) {
                return;
            }
            let mut n = super::desktops::vd_current() + lp as i32;
            if n < 0 {
                return;
            }
            if n >= super::desktops::vd_count() {
                if super::desktops::vd_count() >= VD_MAX {
                    return;
                }
                n = super::desktops::vd_count();
            }
            super::desktops::vd_move(fg, n);
            super::desktops::vd_go(n, true);
        }
        TK_GEST_UP => tv_open(),
        TK_GEST_DOWN => {
            if tv_is_open() {
                tv_close(None);
            } else {
                let _ = unsafe {
                    PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM('D' as usize), LPARAM(0))
                };
            }
        }
        TK_VD_MOVE_TO => {
            for (h, d) in crate::features::windows_compat::virtual_desktops::drain_moves() {
                super::desktops::vd_move(h, d);
            }
        }
        _ => {}
    }
}

/// With `TK_TASKVIEW`: a picture for one of the cards has arrived.
pub(super) const TV_DRAW: isize = 3;

/// Sends a task message (WM_W12_TASK) to the hidden message window; safe from the hook's thread.
pub(crate) fn tk_post(k: i32, lp: isize) {
    let _ = unsafe { PostMessageW(Some(TK_MSG.get()), WM_W12_TASK, WPARAM(k as usize), LPARAM(lp)) };
}

/// window procedure of the class `AetherRSTasks` (message window, overlay UI, click-through layers, HUD).
unsafe extern "system" fn tk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_GETOBJECT && h == ov().ui.get() {
        if let Some(r) = ov_wm_getobject(wp, lp) {
            return r;
        }
    }
    match m {
        WM_NCHITTEST => {
            if h == ov().th.get() || h == ov().bg.get() || super::desktop_hud::vd_is_hud(h) {
                return LRESULT(HTTRANSPARENT as isize); // clicks pass through to ui
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(h), None) };
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if h == ov().ui.get() {
                let x = (lp.0 & 0xFFFF) as i16 as i32; // GET_X_LPARAM
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32; // GET_Y_LPARAM
                ov_mouse(m, x, y);
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if h == ov().ui.get() && ov().mode.get() == OV_TV && ov().rename_desk.get() >= 0 {
                let ch = wp.0 as u16;
                let mut buf = lists().rename_text.borrow_mut();
                if crate::text_edit::typed("tv-rename", &mut buf, ch, 48) {
                    drop(buf);
                    ov_render();
                }
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if ov().drag_item.get() >= 0 {
                ov().drag_item.set(-1);
                ov().drag_on.set(false);
                tv_sync_thumbs();
                ov_render();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            if h == ov().ui.get() && ov().mode.get() == OV_SWITCH {
                let up = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 > 0;
                sw_step(if up { -1 } else { 1 }, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if h == ov().ui.get() {
                ov().track.set(false);
                ov().hot.set(-1);
                ov().desk_hot.set(-1);
                ov_render();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if h == ov().ui.get() {
                tv_key(wp.0 as u16);
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if h == ov().ui.get() && (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && ov().mode.get() == OV_TV {
                tk_post(TK_TASKVIEW, 2);
            }
            return LRESULT(0);
        }
        WM_W12_WALL => {
            crate::features::desktop::window::desk_wall_apply(
                wp,
                HBITMAP(lp.0 as *mut std::ffi::c_void),
                // The UWP host may drop the old desktop window now.
                crate::features::windows_compat::store_host::desk_painted,
            );
            return LRESULT(0);
        }
        WM_W12_TASK => {
            tk_task(wp.0 as i32, lp.0);
            return LRESULT(0);
        }
        WM_TIMER => {
            // The timers are always set on TK_MSG, so they are removed from there.
            let id = wp.0;
            aether_core::anim::beat_end(TK_MSG.get(), id);
            if id == TKT_SWSHOW as usize {
                sw_show();
            } else if id == TKT_SWFADE as usize {
                sw_fade_tick();
            } else if id == TKT_SWGLIDE as usize {
                sw_glide_tick();
            } else if id == TKT_SWOUT as usize {
                sw_out_tick();
            } else if id == TKT_FOCUS as usize {
                super::desktops::vd_focus_now();
            } else if id == TKT_HUD as usize {
                super::desktop_hud::vd_hud_close();
                if ov().mode.get() == OV_NONE {
                    release_mem();
                    trim_soon();
                }
            } else if id == TKT_TVREBUILD as usize {
                tv_relayout();
            } else if id == TKT_TVANIM as usize {
                tv_anim_tick();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Registers the class and makes the hidden message window.
fn tk_create() {
    // SAFETY: WNDCLASSEXW is plain data; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = Some(tk_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSTasks");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when an earlier shell mode registered the class already, which is fine.
    let _ = unsafe { RegisterClassExW(&wc) };
    let tk = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AetherRSTasks"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    TK_MSG.set(tk);
}

/// `TasksStart`: the message window, then the virtual desktop state, wallpaper and gestures.
pub fn tasks_start() {
    if !TK_MSG.get().0.is_null() {
        return;
    }
    tk_create();
    super::desktops::vd_recover();
    super::desktops::vd_scan();
    crate::features::wallpaper::picture::desk_wall_load();
    crate::features::snap::gestures::gest_start(); // touchpad gestures: nothing happens with [gestures] enabled=0 or without a touchpad
}

/// stops gestures, closes the overlay, shows hidden windows again, then cleans up.
pub fn tasks_stop() {
    crate::features::snap::gestures::gest_stop(); // first, so that no new gesture arrives meanwhile
    ov_close();
    super::desktops::vd_reset();
    crate::shell::widgets::bar_desks_now(0, 0, false); // Windows has them again
    WALL_GEN.fetch_add(1, Ordering::SeqCst); // a wallpaper that arrives late is ignored (`desk_wall_apply`)
    ov().alt_tab.set(W12AltTab::default());
    super::desktop_hud::vd_hud_close();
    let tk = TK_MSG.get();
    if !tk.0.is_null() {
        let _ = unsafe { DestroyWindow(tk) };
        TK_MSG.set(ov_null());
    }
}

/// called from the keyboard hook (its own thread); only reads state and posts WM_W12_TASK. Result: 0 = pass, 1 =
/// swallow, 2 = swallow + a Win combination (the caller makes sure that Start doesn't open).
pub fn tasks_key(k: &KBDLLHOOKSTRUCT, wp: usize, win_down: bool) -> i32 {
    if TK_MSG.get().0.is_null() {
        return 0;
    }
    let vk = k.vkCode;
    let down = wp == WM_KEYDOWN as usize || wp == WM_SYSKEYDOWN as usize;
    // SAFETY: GetAsyncKeyState only reads the state of a key.
    let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
    if win_down && down {
        let a = w12_win_task_key(vk, ctrl, shift, alt);
        if a != W12WK_NONE {
            match a {
                W12WK_TASKVIEW => tk_post(TK_TASKVIEW, 0),
                W12WK_DESK_PREV => tk_post(TK_DESK_GO, -1),
                W12WK_DESK_NEXT => tk_post(TK_DESK_GO, 1),
                W12WK_DESK_NEW => tk_post(TK_DESK_NEW, 0),
                W12WK_DESK_CLOSE => tk_post(TK_DESK_CLOSE, 0),
                W12WK_MOVE_PREV => tk_post(TK_MOVE_WIN, -1),
                W12WK_MOVE_NEXT => tk_post(TK_MOVE_WIN, 1),
                _ => {}
            }
            return 2;
        }
    }
    let mut st = ov().alt_tab.get();
    // Correct the Alt state when its release was missed (e.g. Alt+Tab open, then the screen was locked), so that the
    // next keys aren't swallowed and the panel doesn't stay open.
    if (st.state == 1 || st.state == 2)
        && !w12_is_alt_vk(vk)
        && unsafe { GetAsyncKeyState(0x12) } >= 0
    {
        if st.state == 1 {
            tk_post(TK_SW_CANCEL, 0);
        }
        st.state = 0;
    }
    let alt_vk = st.alt_vk; // read it first: w12_alt_tab_key resets the state on COMMIT
    let a = w12_alt_tab_key(&mut st, vk, down, alt, shift, ctrl);
    ov().alt_tab.set(st);
    match a {
        W12AT_STEP_FWD => tk_post(TK_SW_STEP, 1),
        W12AT_STEP_BACK => tk_post(TK_SW_STEP, -1),
        W12AT_UP => tk_post(TK_SW_STEP, SW_VSTEP_UP),
        W12AT_DOWN => tk_post(TK_SW_STEP, SW_VSTEP_DOWN),
        W12AT_CANCEL => tk_post(TK_SW_CANCEL, 0),
        W12AT_COMMIT => tk_post(TK_SW_COMMIT, alt_vk as isize),
        _ => {}
    }
    if a == W12AT_PASS {
        0
    } else {
        1
    }
}
