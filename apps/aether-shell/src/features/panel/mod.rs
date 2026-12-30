//! One layered window (PAN) for Start, Quick Settings, Wi-Fi, Battery and Calendar: it opens above the icon that was
//! clicked, holds the content, and passes on what the person does. `README.md` in this folder has the order of opening and
//! closing, which must not change.

mod contents;
mod state;
mod uia;
mod view;
mod window;

use std::cell::RefCell;
use std::time::Instant;

use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};

use super::panel_area::{self, Ask};
use crate::shell::prelude::*;
use state::State;

pub use state::place_panel_rect;
pub use window::register_class;

static STATE: SyncCell<RefCell<State>> = SyncCell::new(RefCell::new(State::NEW));

/// The only way to the data. `f` calls nothing that can send a message.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.borrow_mut())
}

/// Does what the content asked for, now that it has returned.
fn serve() {
    while let Some(ask) = panel_area::next_ask() {
        match ask {
            Ask::Resize => resize_current(),
            Ask::Animate => sub_anim_kick(),
            Ask::Then(f) => {
                panel_close();
                f();
            }
            Ask::Open(id, page) => {
                let (anchor, bar) = with(|s| (s.anchor, s.bar));
                panel_open(id, anchor, bar);
                if let Some(page) = page {
                    crate::shell::qs_sub::open(page);
                }
            }
        }
    }
}

/// One of Quick Settings' pages, when Quick Settings is open.
pub fn show_page(page: i32) {
    if PANEL_OPEN.get() == PN_QS {
        crate::shell::qs_sub::open(page);
        serve();
    }
}

/// Asks for faster beats while the panel opens.
fn boost_set(on: bool) {
    if with(|s| std::mem::replace(&mut s.boost, on)) != on {
        if on { aether_core::anim::boost_begin() } else { aether_core::anim::boost_end() }
    }
}

/// The content of Quick Settings moves: timer 3 runs until it stands still.
fn sub_anim_kick() {
    let pan = PAN.get();
    if pan.0.is_null() || PANEL_OPEN.get() != PN_QS {
        return;
    }
    if !with(|s| std::mem::replace(&mut s.sub_boost, true)) {
        aether_core::anim::boost_begin();
    }
    aether_core::anim::beat(pan, 3);
}

fn sub_anim_stop() {
    let pan = PAN.get();
    if !pan.0.is_null() {
        aether_core::anim::beat_end(pan, 3);
    }
    if with(|s| std::mem::replace(&mut s.sub_boost, false)) {
        aether_core::anim::boost_end();
    }
}

pub fn panel_close() {
    let was = PANEL_OPEN.get();
    if was < 0 {
        return;
    }
    let close_fullscreen_peek = was == PN_START && FULLSCREEN_START_PEEK.get();
    let restore_fullscreen_mica = close_fullscreen_peek && MICA_FULLSCREEN_SNAPSHOT.get();
    // first: ShowWindow(SW_HIDE) causes WM_ACTIVATE, which would call panel_close again
    PANEL_OPEN.set(-1);
    PAN_HOV.set(-1);
    panel_area::release();
    PAN_DRAG.set(false);
    let pan = PAN.get();
    if !pan.0.is_null() {
        unsafe {
            if GetCapture() == pan {
                let _ = ReleaseCapture();
            }
            aether_core::anim::beat_end(pan, 1);
            let _ = ShowWindow(pan, SW_HIDE);
        }
    }
    boost_set(false);
    sub_anim_stop();
    if was == PN_START {
        FULLSCREEN_START_PEEK.set(false);
        kill_timer(T_NL);
        kill_timer(T_NL_ICON);
        nl_api_close();
        start_reset();
    }
    // release the WMI brightness connection: nothing keeps working while the panel is closed
    if was == PN_QS {
        crate::shell::qs_sub::close();
        qs_release();
    }
    if was == PN_CAL {
        crate::shell::calendar::cal_on_close();
    }
    if restore_fullscreen_mica {
        mica_restore_wallpaper();
    }
    // the shared DIB had grown to the panel's size; the next drawing makes one for the dock again
    release_mem();
    // the panel's memory pages are given back 3 seconds later
    trim_soon();
    if close_fullscreen_peek {
    }
    // the top pills come back when nothing covers them any more
    apply_pills(false);
}

pub fn panel_open(id: i32, anchor_x: i32, bar_top: i32) {
    crate::shell::desk_menu_ui::desk_menu_close();
    let mut pan = PAN.get();
    if pan.0.is_null() {
        let created = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("AetherRSShellPanel"),
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(HI.get()),
                None,
            )
        };
        let Ok(hwnd) = created else { return };
        pan = hwnd;
        PAN.set(pan);
        // one of our layered windows (prop "w12l"): w12_invalidate sends WM_W12_RENDER, not a plain InvalidateRect.
        unsafe {
            let _ = SetPropW(pan, w!("w12l"), Some(HANDLE(1 as *mut std::ffi::c_void)));
        }
    }
    // has to come before apply_pills: TopBlocked reads PANEL_OPEN
    PANEL_OPEN.set(id);
    let from = crate::shell::core_c2::OPEN_FROM.take().unwrap_or_else(crate::shell::core_c2::main_edge);
    with(|s| s.open(anchor_x, bar_top, from, aether_core::anim::is_enabled(), Instant::now()));
    PAN_HOV.set(-1);
    panel_area::release();
    panel_area::forget_asks();
    PAN_DRAG.set(false);
    QS_SCROLL.set(0);
    let mut cw = 0;
    let mut ch = 0;
    contents::measure(id, &mut cw, &mut ch);
    if id == PN_START {
        set_timer(T_NL, 10000);
        set_timer(T_NL_ICON, 300);
    }
    let (wx, wy, ww, wh) = view::place(cw, ch);
    // Capture the real live windows behind the panel right before it becomes visible!
    crate::shell::core_c2::live_glass_capture(true);
    unsafe {
        let _ = SetWindowPos(pan, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    view::render(pan);
    unsafe {
        let _ = ShowWindow(pan, if id == PN_START { SW_SHOW } else { SW_SHOWNOACTIVATE });
        // Guarantee Start and shell panels reliably claim keyboard focus (even when opened from a
        // WS_EX_NOACTIVATE taskbar click or while another app holds foreground lock).
        let _ = BringWindowToTop(pan);
        let _ = SetForegroundWindow(pan);
        if GetForegroundWindow() != pan {
            let fg = GetForegroundWindow();
            let ft = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
            let me = GetCurrentThreadId();
            if ft != 0 && ft != me && AttachThreadInput(me, ft, true).as_bool() {
                let _ = BringWindowToTop(pan);
                let _ = SetForegroundWindow(pan);
                let _ = SetActiveWindow(pan);
                let _ = AttachThreadInput(me, ft, false);
            }
        }
        // Final fallback when foreground lock / UIPI blocks AttachThreadInput (e.g. elevated app focused):
        // a harmless synthetic Alt key-up satisfies Windows's foreground-change rule so Start Search accepts typing.
        if GetForegroundWindow() != pan {
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
            let _ = BringWindowToTop(pan);
            let _ = SetForegroundWindow(pan);
        }
        let _ = SetFocus(Some(pan));
        if aether_core::anim::is_enabled() {
            boost_set(true);
            aether_core::anim::beat(pan, 1);
        }
    }
    // a panel is open: the top pills are hidden (TopBlocked)
    apply_pills(false);
}

/// Re-measure and smoothly reposition the currently open panel (e.g., when a notification expands wider).
fn resize_current() {
    let id = PANEL_OPEN.get();
    let pan = PAN.get();
    if id < 0 || pan.0.is_null() {
        return;
    }
    let mut cw = 0;
    let mut ch = 0;
    contents::measure(id, &mut cw, &mut ch);
    let (wx, wy, ww, wh) = view::place(cw, ch);
    with(|s| s.up = 0);
    unsafe {
        let _ = SetWindowPos(pan, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    view::render(pan);
}

pub fn panel_toggle(id: i32, anchor_x: i32, bar_top: i32) {
    crate::shell::desk_menu_ui::desk_menu_close();
    if PANEL_OPEN.get() == id {
        panel_close();
        return;
    }
    // the old tray flyout doesn't show together with a panel
    crate::features::tray::close_flyout();
    // close another open panel first: a pill doesn't activate its window, so there is no WM_ACTIVATE
    panel_close();
    panel_open(id, anchor_x, bar_top);
}

/// Actions that close the panel and then open something else (Settings, a program, a shortcut).
pub fn pan_uri(uri: &str) {
    panel_close();
    // shell mode: Store apps and Settings without Explorer when possible
    shell_open(uri);
}

pub fn pan_keys(k1: u16, k2: u16, k3: u16) {
    panel_close();
    send_keys(k1, k2, k3);
}
