//! The window, its messages and timers, start and stop.

use windows::Win32::System::Power::{HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification};
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use crate::battery::{BAT, CHARGING, HAS_BAT};
use crate::ids::{NT_HOTKEY, WM_W12_RENDER};
use crate::media::MEDIA;
use crate::mica::mica_moved;
use crate::network::NET;
use crate::notch::state::{HUD_VOL, NTT_HOME, NTT_NOTES, NT_HUD, NT_IDLE, NT_OPEN, NT_PEEK};
use crate::prefs::{NOTCH_ALWAYS, NOTCH_MEDIA_TEMP, NOTCH_ON, ini_write};
use crate::prelude::*;
use crate::session::{FULLSCREEN, QUITTING};
use crate::sys_metrics::{SYS_TIMER, sys_sample};
use crate::volume::{EP_VOL, VOL};
use crate::win::{HI, MSG, sf};
use super::act::nt_act;
use super::choices::{is_slider, slide};
use super::edit::{notch_enter_edit, nt_arrange_menu};
use super::focus::{focus_end_if_due, focus_phase, focus_reset, focus_toggle, focus_view, pm_news, pm_running, pm_sync};
use super::hud::{NT_BRI_GUID, notch_battery_alert, notch_plug, nt_vol_drag, nt_vol_set};
use super::ids::{
    NI_BODY, NI_EDIT, NI_NOTE, NI_SEEK, NI_SHELF_DRAG_ALL, NI_SHELF_ITEM, NI_TAB, NI_VOLTRK,
    NTT_NOTIF, NTT_SHELF,
};
use super::keys::{nt_char, nt_key};
use super::messages::{nt_notif_next, nt_notif_wheel};
use super::open::{notch_invalidate, notch_open_notifications, nt_close, nt_show_temp};
use super::pages::{CARDS, PAGES, nt_cards, nt_refit, pages_load, reorder_slot};
use super::parts::{nt_hit_at, nt_inval, nt_local};
use super::place::{EdgeHold, nt_boost_set, nt_go, nt_idle_apply, nt_poll, nt_poll_arm, nt_target, nt_tick};
use super::render::notch_render;
use super::shelf::{NT_SHELF_MAX, nt_shelf_copy_one, nt_shelf_wheel};
use super::shelf_drag::{nt_shelf_register_drop, nt_shelf_start_drag, nt_shelf_unregister_drop};
use super::studio;
use super::song::{
    notch_media, nt_always, nt_can_hover, nt_live_on, nt_live_sync, nt_seek_drag, nt_viz_sync, nt_viz_tick,
};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_alive, nt_tick64};

static NT_TRACK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_DRAG_LAST_MS: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static NT_DRAG_ITEM: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static NT_DRAG_X0: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
// Brightness notification registration (RegisterPowerSettingNotification); 0 when not registered.
static NT_BRI_REG: SyncCell<Cell<HPOWERNOTIFY>> = SyncCell::new(Cell::new(HPOWERNOTIFY(0)));
static NT_WHEEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
// State change marker for the timer 3 redraw trigger (equivalent of s_sig in NtTimer).
static NT_SIG_S: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

// Dispatch timer notch.
// 1 = animation, 2 = peek/HUD ended, 3 = seconds while open, 4 = pomodoro, 5 = cursor polling.
fn nt_timer(id: usize) {
    let h = NT_WND.get();
    match id {
        1 => nt_tick(),
        2 => {
            // SAFETY: timer 2 is set on this notch window (h).
            let _ = unsafe { KillTimer(Some(h), 2) };
            let st = NT_STATE.get();
            if st != NT_PEEK && st != NT_HUD {
                return;
            }
            let mut pt = POINT::default();
            // SAFETY: GetCursorPos writes to pt, which lives for the call.
            let got = unsafe { GetCursorPos(&mut pt) }.is_ok();
            let mut wr = RECT::default();
            // SAFETY: GetWindowRect writes to wr, which lives for the call.
            let got_wr = unsafe { GetWindowRect(h, &mut wr) }.is_ok();
            // the gap between the screen edge and the island counts as part of it
            let top = wr.top.min(crate::monitors::target_monitor().monitor.top);
            let in_win = got_wr && pt.x >= wr.left && pt.x < wr.right && pt.y >= top && pt.y < wr.bottom;
            if got && in_win {
                // SAFETY: h is the notch window already created.
                unsafe { SetTimer(Some(h), 2, 400, None) };
                return;
            }
            if st == NT_HUD && nt_notif_next() {
                return;
            }
            NOTCH.hover_peek.set(false);
            NOTCH.full.set(false);
            NOTCH.drop.peek.set(false);
            // a song that is still playing returns to the compact island; otherwise idle
            nt_go(if nt_live_on() && !NOTCH_MEDIA_TEMP.get() { NT_PEEK } else { NT_IDLE });
            nt_viz_sync();
        }
        5 => nt_poll(),
        6 => nt_viz_tick(),
        7 => {
            // Media pause limit (NT_PAUSE_MS) reached: one-shot timer, then sync the island.
            // SAFETY: KillTimer only uses the notch window handle and timer id.
            let _ = unsafe { KillTimer(Some(h), 7) };
            nt_live_sync();
        }
        3 => {
            if NT_STATE.get() != NT_OPEN {
                // SAFETY: timer 3 is set on this notch window (h).
                let _ = unsafe { KillTimer(Some(h), 3) };
                return;
            }
            NOTCH.seconds.set(NOTCH.seconds.get().wrapping_add(1));
            // Safety net: activation failed (Windows focus lock) or focus moved without WM_ACTIVATE.
            // Do not auto-close while an external OLE drag-over is hovering over the Shelf.
            // SAFETY: GetForegroundWindow takes no pointer.
            let fg = unsafe { GetForegroundWindow() };
            if fg != h && !NOTCH.drop.hover.get() {
                nt_close(false);
                return;
            }
            if !SYS_TIMER.get() && (NOTCH.seconds.get() & 1) == 0 {
                sys_sample();
            }
            // Redraw only when something moves: Home, countdown, or the "Copied"/"Saved" marker.
            let sig = (BAT.get() & 0xFF)
                | (if CHARGING.get() { 0x100 } else { 0 })
                | (if HAS_BAT.get() { 0x200 } else { 0 })
                | (NET.get() << 10);
            let now = nt_tick64();
            let mut need = sig != NT_SIG_S.get() || (NOTCH.tab.get() != NTT_NOTES && pm_running());
            if NOTCH.tab.get() == NTT_HOME {
                need = need || (NOTCH.seconds.get() & 1) == 0 || MEDIA.borrow().status == 4;
            } else if NOTCH.tab.get() == NTT_NOTES {
                need = need
                    || now.wrapping_sub(NOTCH.notes.copied_at.get()) < 2600
                    || now.wrapping_sub(NOTCH.notes.saved_at.get()) < 2600;
            }
            NT_SIG_S.set(sig);
            if need {
                nt_inval();
            }
        }
        4 => {
            // SAFETY: timer 4 is set on this notch window (h).
            let _ = unsafe { KillTimer(Some(h), 4) };
            focus_end_if_due();
            pm_sync();
            if NT_STATE.get() == NT_IDLE {
                notch_invalidate(); // timer dot gone: the island width changes
            }
        }
        _ => {}
    }
}

// Cursor coordinates from lParam (GET_X_LPARAM / GET_Y_LPARAM).
fn nt_lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as i16 as i32
}

fn nt_lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as i16 as i32
}

// Notch window procedure.
unsafe extern "system" fn notch_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        mica_moved(h, lp);
    }
    crate::hooks::widgets_stage_watch(m, lp);
    if m >= 0xC000 && m == aether_shell_core::focus::changed_msg() {
        pm_news();
        return LRESULT(0);
    }
    match m {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => {
            // idle/peek does not steal focus
            let ma = if NT_STATE.get() == NT_OPEN { MA_ACTIVATE } else { MA_NOACTIVATE };
            return LRESULT(ma as isize);
        }
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            notch_render();
            return LRESULT(0);
        }
        WM_TIMER => {
            nt_timer(wp.0);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // click outside = close (except while an OLE drag-over is active on the Shelf)
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && NT_STATE.get() == NT_OPEN && !NOTCH.drop.hover.get() {
                nt_close(false);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            nt_key(VIRTUAL_KEY(wp.0 as u16));
            return LRESULT(0);
        }
        WM_CHAR => {
            nt_char(wp.0 as u16);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            if NT_STATE.get() == NT_OPEN && !NOTCH.settings_open.get() {
                if NOTCH.tab.get() == NTT_SHELF {
                    nt_shelf_wheel(delta);
                    return LRESULT(0);
                }
                if NOTCH.tab.get() == NTT_NOTIF {
                    nt_notif_wheel(delta);
                    return LRESULT(0);
                }
            }
            if NOTCH.edit.on.get() && NOTCH.hover.get() >= NI_EDIT {
                return LRESULT(0);
            }
            // volume 2% per notch over the visible island; peek/HUD turns into the volume HUD
            if NT_STATE.get() == NT_IDLE || EP_VOL.borrow().is_none() || VOL.get() < 0 {
                return LRESULT(0);
            }
            NT_WHEEL.set(NT_WHEEL.get() + delta);
            let step = (WHEEL_DELTA / 2) as i32;
            let d = NT_WHEEL.get() / step;
            NT_WHEEL.set(NT_WHEEL.get() - d * step);
            if d == 0 {
                return LRESULT(0);
            }
            nt_vol_set(VOL.get() + d);
            if NT_STATE.get() != NT_OPEN {
                NOTCH.hud.kind.set(HUD_VOL);
                nt_show_temp(NT_HUD, 1500);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            let down = NOTCH.down.get();
            if down == NI_VOLTRK || down == NI_SEEK {
                NOTCH.down.set(-1);
                NOTCH.song.scrub.set(-1.0);
                nt_inval();
            } else if is_slider(down) {
                NOTCH.down.set(-1);
                studio::step_end();
            }
            NOTCH.shelf.press.set((-1, 0, 0));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            // SAFETY: GetCapture only reads the current mouse capture window.
            let captured = unsafe { GetCapture() } == h;
            if NOTCH.down.get() == NI_VOLTRK && captured {
                nt_vol_drag(mx); // dragging volume
                return LRESULT(0);
            }
            if NOTCH.down.get() == NI_SEEK && captured {
                nt_seek_drag(mx, false); // drag-and-drop timeline scrubbing
                return LRESULT(0);
            }
            if captured && is_slider(NOTCH.down.get()) {
                slide(NOTCH.down.get(), mx);
                return LRESULT(0);
            }
            if NOTCH.edit.drag_kind.get() != 0 && (wp.0 & 0x0001) != 0 {
                let lx = nt_local(mx as f32);
                NOTCH.edit.drag_x.set(lx);
                if !NOTCH.edit.dragging.get() && (lx - NT_DRAG_X0.get()).abs() >= sf(6.0) {
                    NOTCH.edit.dragging.set(true);
                    NOTCH.down.set(-1);
                }
                if NOTCH.edit.dragging.get() {
                    // Throttle drag repaints to ~60-70Hz to eliminate high-DPI mouse-polling move lag (Part C).
                    let now = nt_tick64();
                    if now.saturating_sub(NT_DRAG_LAST_MS.get()) >= 14 {
                        NT_DRAG_LAST_MS.set(now);
                        nt_inval();
                    }
                    return LRESULT(0);
                }
            }
            let (sp_id, sp_x, sp_y) = NOTCH.shelf.press.get();
            if sp_id >= 0 && (wp.0 & 0x0001) != 0 {
                if (mx - sp_x).abs() >= 5 || (my - sp_y).abs() >= 5 {
                    NOTCH.shelf.press.set((-1, 0, 0));
                    NOTCH.down.set(-1);
                    nt_shelf_start_drag(h, sp_id);
                    return LRESULT(0);
                }
            }
            // TME_HOVER is re-armed on every move while idle: WM_MOUSEHOVER arrives after the cursor rests for 150 ms
            let can_hover = nt_can_hover();
            let hover = if can_hover { TME_HOVER.0 } else { 0 };
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TRACKMOUSEEVENT_FLAGS(TME_LEAVE.0 | hover),
                hwndTrack: h,
                dwHoverTime: 150,
            };
            if !NT_TRACK.get() || can_hover {
                // SAFETY: t lives for the call.
                let _ = unsafe { TrackMouseEvent(&mut t) };
                NT_TRACK.set(true);
            }
            if NT_STATE.get() == NT_PEEK || NT_STATE.get() == NT_HUD {
                // cursor over the island: do not hide
                let _ = unsafe { KillTimer(Some(h), 2) };
            }
            let hit = nt_hit_at(mx, my);
            if hit != NOTCH.hover.get() {
                NOTCH.hover.set(hit);
                nt_inval();
            }
            return LRESULT(0);
        }
        WM_MOUSEHOVER => {
            if nt_can_hover() && NOTCH.progress.get() >= 1.0 {
                NOTCH.hover_peek.set(true);
                nt_go(NT_PEEK);
                let _ = unsafe { KillTimer(Some(h), 2) };
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            NT_TRACK.set(false);
            if NOTCH.hover.get() != -1 {
                NOTCH.hover.set(-1);
                nt_inval();
            }
            if NT_STATE.get() == NT_PEEK || NT_STATE.get() == NT_HUD {
                // cursor left: disappears ±1 second later
                let _ = unsafe { SetTimer(Some(h), 2, if NOTCH.hover_peek.get() { 500 } else { 1200 }, None) };
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            let hit = nt_hit_at(mx, my);
            NOTCH.down.set(hit);
            if hit < 0 && NT_STATE.get() == NT_OPEN {
                if !NOTCH.edit.on.get() {
                    nt_close(true); // shadow outside the shape
                }
                return LRESULT(0);
            }
            if hit == NI_VOLTRK {
                // click on the track = jump there
                // SAFETY: SetCapture only sets the mouse capture to this notch window.
                let _ = unsafe { SetCapture(h) };
                nt_vol_drag(mx);
                return LRESULT(0);
            }
            if hit == NI_SEEK {
                // press on timeline = start interactive scrub drag
                let _ = unsafe { SetCapture(h) };
                nt_seek_drag(mx, false);
                return LRESULT(0);
            }
            if is_slider(hit) {
                // SAFETY: as above.
                let _ = unsafe { SetCapture(h) };
                studio::step_begin();
                slide(hit, mx);
                return LRESULT(0);
            }
            if NOTCH.edit.on.get() && NT_STATE.get() == NT_OPEN && !NOTCH.settings_open.get() {
                let lx = nt_local(mx as f32);
                if (NI_TAB..NI_TAB + 8).contains(&hit) {
                    if let Some(pidx) = PAGES.iter().position(|(_, id)| *id == hit - NI_TAB) {
                        NOTCH.edit.drag_kind.set(1);
                        NT_DRAG_ITEM.set(pidx);
                        NT_DRAG_X0.set(lx);
                        NOTCH.edit.drag_x.set(lx);
                        NOTCH.edit.dragging.set(false);
                    }
                } else if NOTCH.tab.get() == NTT_HOME && hit < NI_EDIT {
                    if let Some((cidx, _)) = NOTCH.columns.borrow().iter().find(|(_, (l, r))| lx >= *l && lx < *r).copied() {
                        NOTCH.edit.drag_kind.set(2);
                        NT_DRAG_ITEM.set(cidx);
                        NT_DRAG_X0.set(lx);
                        NOTCH.edit.drag_x.set(lx);
                        NOTCH.edit.dragging.set(false);
                    }
                } else {
                    NOTCH.edit.drag_kind.set(0);
                    NOTCH.edit.dragging.set(false);
                }
            } else {
                NOTCH.edit.drag_kind.set(0);
                NOTCH.edit.dragging.set(false);
            }
            if hit == NI_SHELF_DRAG_ALL || (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit) {
                NOTCH.shelf.press.set((hit, mx, my));
            } else {
                NOTCH.shelf.press.set((-1, 0, 0));
            }
            nt_inval();
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            let hit = nt_hit_at(mx, my);
            let down = NOTCH.down.get();
            NOTCH.down.set(-1);
            NOTCH.shelf.press.set((-1, 0, 0));
            if NOTCH.edit.dragging.get() {
                let kind = NOTCH.edit.drag_kind.get();
                let item = NT_DRAG_ITEM.get();
                let cx = nt_local(mx as f32);
                NOTCH.edit.drag_kind.set(0);
                NOTCH.edit.dragging.set(false);
                studio::step_begin();
                if kind == 1 {
                    let mut v = crate::prefs::NOTCH_PAGES.borrow().clone();
                    if let Some(from) = v.iter().position(|&x| x == item) {
                        let rects = NOTCH.edit.tab_rects.borrow();
                        let to = rects
                            .iter()
                            .position(|(_, (l, r))| cx < (*l + *r) * 0.5)
                            .unwrap_or(v.len().saturating_sub(1))
                            .min(v.len().saturating_sub(1));
                        if reorder_slot(&mut v, from, to) {
                            let all: Vec<&str> = v.iter().map(|&i| PAGES[i].0).collect();
                            let _ = ini_write("shell", "notchpages", &all.join(","));
                            pages_load();
                        }
                    }
                } else if kind == 2 {
                    let mut v = nt_cards();
                    if let Some(from) = v.iter().position(|&x| x == item) {
                        let cols = NOTCH.columns.borrow();
                        let to = cols
                            .iter()
                            .position(|(_, (l, r))| cx < (*l + *r) * 0.5)
                            .unwrap_or(v.len().saturating_sub(1))
                            .min(v.len().saturating_sub(1));
                        if reorder_slot(&mut v, from, to) {
                            let all: Vec<&str> = v.iter().map(|&i| CARDS[i].0).collect();
                            let _ = ini_write("shell", "notchcards", &all.join(","));
                            pages_load();
                        }
                    }
                }
                studio::step_end();
                nt_refit();
                nt_inval();
                return LRESULT(0);
            }
            NOTCH.edit.drag_kind.set(0);
            if is_slider(down) {
                // SAFETY: as above.
                if unsafe { GetCapture() } == h {
                    let _ = unsafe { ReleaseCapture() };
                }
                studio::step_end();
                nt_inval();
                return LRESULT(0);
            }
            if down == NI_VOLTRK {
                // SAFETY: GetCapture and ReleaseCapture only manage the mouse capture.
                if unsafe { GetCapture() } == h {
                    let _ = unsafe { ReleaseCapture() };
                }
                nt_inval();
                return LRESULT(0);
            }
            if down == NI_SEEK {
                if unsafe { GetCapture() } == h {
                    let _ = unsafe { ReleaseCapture() };
                }
                nt_seek_drag(mx, true);
                NOTCH.song.scrub.set(-1.0);
                nt_inval();
                return LRESULT(0);
            }
            // the click position (window coordinates) is used by NI_SEEK in nt_act to compute the seek fraction
            NOTCH.click_x.set(mx as f32);
            if hit >= 0 && hit == down {
                crate::log::timed(&format!("notch action {hit}"), || nt_act(hit));
            }
            nt_inval();
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let hit = nt_hit_at(nt_lp_x(lp), nt_lp_y(lp));
            if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit) {
                nt_shelf_copy_one((hit - NI_SHELF_ITEM) as usize);
                nt_inval();
                return LRESULT(0);
            }
            if nt_arrange_menu(hit, nt_lp_x(lp)) {
                return LRESULT(0);
            }
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT
                && NOTCH.hover.get() >= 0
                && (NOTCH.hover.get() != NI_BODY || NT_STATE.get() != NT_OPEN)
            {
                let cur = if NOTCH.hover.get() == NI_NOTE { IDC_IBEAM } else { IDC_HAND };
                // SAFETY: LoadCursorW with a system cursor (hinstance None) does not read caller memory.
                if let Ok(c) = unsafe { LoadCursorW(None, cur) } {
                    // SAFETY: SetCursor takes the cursor handle just loaded.
                    let _ = unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1); // TRUE
            }
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

// Compare two UTF-16 titles up to the first NUL (equivalent of wcscmp).
pub(super) fn nt_title_eq(a: &[u16], b: &[u16]) -> bool {
    let la = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    let lb = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    a[..la] == b[..lb]
}

// Create the notch window once, when the feature is on (or recover if its HWND was lost).
pub fn notch_create() {
    if !NOTCH_ON.get() {
        return;
    }
    if nt_alive() {
        return;
    }
    if !NT_WND.get().0.is_null() {
        crate::log::log("notch: window was lost, recreating");
        NT_WND.set(HWND(std::ptr::null_mut()));
        NOTCH.shown.set(false);
        NOTCH.poll_ms.set(0);
    }
    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(notch_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSShellNotch");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when the class is already registered by an earlier call: ignored (same as C).
    let _ = unsafe { RegisterClassExW(&wc) };
    let h = match unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("AetherRSShellNotch"),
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
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    NT_WND.set(h);
    super::hint::load();
    // our own layered window (prop "w12l"): w12_invalidate sends WM_W12_RENDER, not a raw InvalidateRect.
    // SAFETY: h is the window just created; HANDLE(1) is only a property marker.
    let _ = unsafe { SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void))) };
    NOTCH.started_at.set(nt_tick64());
    *NOTCH.song.last_title.borrow_mut() = MEDIA.borrow().title;
    notch_shortcut();
    // SAFETY: NT_BRI_GUID lives for the call; the main message window is the recipient.
    let reg = unsafe {
        RegisterPowerSettingNotification(HANDLE(MSG.get().0), &NT_BRI_GUID, DEVICE_NOTIFY_WINDOW_HANDLE)
    };
    NT_BRI_REG.set(reg.unwrap_or(HPOWERNOTIFY(0)));
    nt_shelf_register_drop(h);
    crate::island_host::start();
    crate::shell_downloads::follow(true);
    notch_sync();
    pm_sync();
    aether_core::pe_info::wake_clock_alarms_if_any();
}

/// The calls of `crate::hooks` that the notch answers. `aetherwidgets.exe` never names this, so the linker leaves the
/// whole notch out of it.
pub const NOTCH_CALLS: crate::hooks::NotchCalls = crate::hooks::NotchCalls {
    notch_pages_load: pages_load,
    notch_media: notch_media,
    notch_invalidate: notch_invalidate,
    notch_battery_alert: notch_battery_alert,
    notch_plug: notch_plug,
    notch_enter_edit: notch_enter_edit,
    notch_open_notifications: notch_open_notifications,
    notch_bars: nt_viz_sync,
    focus_view: focus_view,
    focus_phase: focus_phase,
    focus_toggle: focus_toggle,
    focus_reset: focus_reset,
    focus_end_if_due: focus_end_if_due,
};

/// Win+Alt+N. The shell keeps it without a notch: then it opens the panel behind the clock.
pub fn notch_shortcut() {
    // SAFETY: MSG is the main message window; id NT_HOTKEY is only used by the notch.
    let _ = unsafe {
        RegisterHotKey(
            Some(MSG.get()),
            NT_HOTKEY,
            HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0 | MOD_NOREPEAT.0),
            'N' as u32,
        )
    };
}

// Release the notch window and its system registrations.
pub fn notch_destroy() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    nt_shelf_unregister_drop(h);
    if QUITTING.get() || crate::bar::FLY.get().0.is_null() {
        // SAFETY: the hotkey id and message window are the same as at registration.
        let _ = unsafe { UnregisterHotKey(Some(MSG.get()), NT_HOTKEY) };
    }
    let reg = NT_BRI_REG.get();
    if reg.0 != 0 {
        // SAFETY: the handle comes from RegisterPowerSettingNotification.
        let _ = unsafe { UnregisterPowerSettingNotification(reg) };
        NT_BRI_REG.set(HPOWERNOTIFY(0));
    }
    NOTCH.shown.set(false);
    NOTCH.poll_ms.set(0);
    crate::shell_downloads::follow(false);
    crate::island_host::stop();
    // SAFETY: h is the notch window created by notch_create.
    if unsafe { IsWindow(Some(h)) }.as_bool() {
        let _ = unsafe { DestroyWindow(h) };
    }
    NT_WND.set(HWND(std::ptr::null_mut()));
    if !QUITTING.get() {
        pm_sync(); // a session that runs goes on
    }
}

/// Zero-cost periodic liveness check (every 10 s): only acts if the notch window was lost or polling stopped.
pub fn notch_watchdog() {
    if QUITTING.get() || !NOTCH_ON.get() {
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    if NOTCH.shown.get() && NOTCH.full_screen.get() != 1 && NOTCH.poll_ms.get() == 0 {
        nt_poll_arm(160);
    }
    super::hint::look();
}

/// Self-healing sync after settings, theme, DPI, display, or sleep changes.
/// Recreates the notch if its window was lost, re-arms edge polling, and re-asserts position & Z-order.
pub fn notch_ensure() {
    if QUITTING.get() {
        return;
    }
    if !NOTCH_ON.get() {
        if !NT_WND.get().0.is_null() {
            notch_destroy();
        }
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    notch_sync();
    if NOTCH.shown.get() {
        let h = NT_WND.get();
        if NT_STATE.get() == NT_IDLE {
            let vis = unsafe { IsWindowVisible(h) }.as_bool();
            let want_vis = nt_always();
            let t = nt_target(NT_IDLE);
            let to = NOTCH.target.get();
            if vis != want_vis || (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
                nt_idle_apply();
            } else if want_vis {
                unsafe {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        } else {
            unsafe {
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            notch_invalidate();
        }
        if NOTCH.full_screen.get() != 1 && NOTCH.poll_ms.get() == 0 {
            nt_poll_arm(160);
        }
    }
}

/// User setting for the kind of full screen in front (0 hide, 1 notifications, 2 notifications + media).
pub(crate) fn nt_fs_policy() -> u8 {
    match crate::session::FS_KIND.get() {
        1 => crate::prefs::NOTCH_FS_VIDEO.get(),
        _ => crate::prefs::NOTCH_FS_GAME.get(),
    }
}

/// true = full screen in "notifications only" mode: no media peek, media island, or cursor zone.
pub(super) fn nt_fs_quiet() -> bool {
    NOTCH.full_screen.get() == 1
}

// Shown unless exiting or full screen with the "hide" setting.
// Called from ApplyPills when the focus/full-screen state changes.
pub fn notch_sync() {
    if NOTCH_ON.get() && !QUITTING.get() && !nt_alive() {
        notch_create();
        return;
    }
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let fs = FULLSCREEN.get();
    let pol = if fs { nt_fs_policy() } else { 0 };
    let want = !QUITTING.get() && (!fs || pol > 0);
    let mode = if fs && want { pol } else { 0 };
    if want == NOTCH.shown.get() && mode == NOTCH.full_screen.get() {
        if want {
            if mode != 1 && NOTCH.poll_ms.get() == 0 {
                nt_poll_arm(160);
            }
            if NT_STATE.get() == NT_IDLE && nt_always() && !unsafe { IsWindowVisible(h) }.as_bool() {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        }
        return;
    }
    NOTCH.full_screen.set(mode);
    if want && NOTCH.shown.get() {
        // may still show, only the mode changes (entering/leaving full screen): a HUD/notification that is
        // showing is left to finish on its own; other states return to idle.
        if NT_STATE.get() != NT_HUD {
            if NT_STATE.get() == NT_OPEN {
                nt_close(false);
            }
            nt_go(NT_IDLE);
        }
        nt_idle_apply();
        nt_poll_arm(if mode == 1 { 0 } else { 160 });
        if mode != 1 {
            nt_live_sync();
        }
        return;
    }
    if !want {
        if NT_STATE.get() == NT_OPEN {
            // SAFETY: the timers and window styles belong to this notch window.
            let _ = unsafe { KillTimer(Some(h), 3) };
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
            unsafe { SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize) };
        }
        // SAFETY: removing timers and mouse capture on this notch window.
        aether_core::anim::beat_end(h, 1);
        nt_boost_set(false);
        let _ = unsafe { KillTimer(Some(h), 2) };
        let _ = unsafe { KillTimer(Some(h), 6) };
        if unsafe { GetCapture() } == h {
            let _ = unsafe { ReleaseCapture() };
        }
    }
    // "may show"; in the idle state the window stays hidden until the hot zone triggers
    NOTCH.shown.set(want);
    NT_STATE.set(NT_IDLE);
    crate::media_worker::set_tl_hot(false);
    NOTCH.prev.set(NT_IDLE);
    NOTCH.progress.set(1.0);
    NOTCH.hover.set(-1);
    NOTCH.down.set(-1);
    NOTCH.edge.set(EdgeHold::default());
    NOTCH.target.set(nt_target(NT_IDLE));
    // SAFETY: h is a valid notch window.
    if want && NOTCH_ALWAYS.get() && mode == 0 {
        // notchalways=1: the idle line stays visible at the top center edge (not over video/games)
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        notch_render();
    } else {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
    // hidden or "notifications only": no cursor zone polling at all
    nt_poll_arm(if want && mode != 1 { 160 } else { 0 });
    if want {
        nt_live_sync(); // back from full screen: the compact media island shows again right away when playing
        nt_notif_next(); // notifications queued before hiding
    }
}
