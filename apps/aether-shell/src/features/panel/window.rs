//! The window's procedure: which message goes to the window itself and which to the content, and Start's edges.

use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::bar::{MAXAPPS, PANEL_OPEN, PN_QS, PN_START};
use aether_shell_rt::ids::{WM_W12_BRI, WM_W12_RENDER};
use aether_shell_rt::mica::mica_moved;
use aether_shell_rt::prefs::ini_write;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::{reg_class, s, sf, w12_invalidate};
use crate::features::quick_settings;
use crate::features::panel_area::{self, pan_hit_at};
use crate::features::panel_area::ids::{
    PAN_DRAG, PAN_HOV, PAN_ID_BRI_TRACK, PAN_ID_START_PIN, PAN_ID_VOL_TRACK, START_CONTEXT_MENU_OPEN,
};
use crate::features::start::{start_char, start_context_menu, start_context_menu_message, start_key, start_wheel};
use crate::shell::points::{lp_x, lp_y};
use super::{contents, panel_close, sub_anim_stop, with};
use super::state::{BOTTOM, LEFT, RIGHT, Resize, TOP, edges_at};
use super::view::{self, margin};

pub fn register_class() {
    reg_class(w!("AetherRSShellPanel"), Some(proc), WNDCLASS_STYLES(0), true);
}

/// Start can be made wider and higher at its edges; the size is kept in `[shell] startW` and `startH`, and how far that
/// moved it from the taskbar in `startY`.
fn start_edge_mask(h: HWND, x: i32, y: i32) -> u8 {
    if PANEL_OPEN.get() != PN_START {
        return 0;
    }
    let mut rc = RECT::default();
    if unsafe { GetClientRect(h, &mut rc) }.is_err() {
        return 0;
    }
    let m = margin();
    edges_at((m, m, rc.right - m, rc.bottom - m), x, y, s(9.0).max(7))
}

fn start_resize_apply(h: HWND) {
    let Some(resize) = with(|s| s.resize).filter(|_| PANEL_OPEN.get() == PN_START) else { return };
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let work = crate::shell::monitors::target_monitor().work;
    let max_w = ((work.right - work.left) - s(32.0)).clamp(s(560.0), s(1120.0));
    let max_h = ((work.bottom - work.top) - s(32.0)).clamp(s(480.0), s(900.0));
    let (nw, nh, top) = resize.size_at((pt.x, pt.y), (s(560.0), s(480.0)), (max_w, max_h));
    with(|s| s.off = 0);
    let home = view::place(nw, nh).1;
    let off = top - margin() - home;
    // Close to the taskbar it is at its usual place again.
    with(|st| st.off = if off.abs() < s(10.0) { 0 } else { off });
    let (wx, wy, ww, wh) = view::place(nw, nh);
    with(|s| (s.up, s.off) = (0, wy - home));
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    view::render(h);
}

fn drag(x: i32) {
    if PANEL_OPEN.get() == PN_QS {
        quick_settings::drag((x - margin()) as f32);
    }
}

fn wheel_delta(wp: WPARAM) -> i32 {
    ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// Two corners share the slanted pointer.
const NW: u8 = LEFT | TOP;
const SE: u8 = RIGHT | BOTTOM;

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        // it moved: the glass shows another part of the wallpaper
        mica_moved(h, lp);
    }
    if START_CONTEXT_MENU_OPEN.get() {
        let mut context_result = LRESULT(0);
        if start_context_menu_message(h, m, wp, lp, &mut context_result) {
            return context_result;
        }
    }
    match m {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            // Coalesce any queued rapid WM_CHAR / WM_MOUSEWHEEL messages for Start Menu BEFORE rendering
            // so fast typing or fast wheel flicks never build a frame backlog behind UpdateLayeredWindow.
            if PANEL_OPEN.get() == PN_START {
                let mut qm = MSG::default();
                let mut drained = 0u32;
                while drained < 24 && PeekMessageW(&mut qm, Some(h), WM_CHAR, WM_CHAR, PM_REMOVE).as_bool() {
                    start_char(qm.wParam.0 as u16);
                    drained += 1;
                }
                let mut wdelta = 0i32;
                let mut wcount = 0u32;
                while wcount < 16 && PeekMessageW(&mut qm, Some(h), WM_MOUSEWHEEL, WM_MOUSEWHEEL, PM_REMOVE).as_bool() {
                    wdelta = wdelta.saturating_add(wheel_delta(qm.wParam));
                    wcount += 1;
                }
                if wdelta != 0 {
                    start_wheel(wdelta);
                }
            }
            view::render(h);
            return LRESULT(0);
        }
        WM_TIMER => {
            match wp.0 {
                1 => view::tick(),
                // a Quick Settings tile held for 0.5 seconds: open its settings; releasing the button doesn't switch
                // it
                2 => {
                    let _ = KillTimer(Some(h), 2);
                    if PANEL_OPEN.get() == PN_QS && quick_settings::is_tile(panel_area::pan_down()) {
                        contents::hold(panel_area::release()); // closes the panel
                    }
                }
                3 => {
                    if quick_settings::tick() {
                        view::render(h);
                    } else {
                        sub_anim_stop();
                    }
                }
                88 => {
                    let _ = KillTimer(Some(h), 88);
                    w12_invalidate(h, None, false);
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // a click outside closes it
            if (wp.0 & 0xFFFF) == WA_INACTIVE as usize && !START_CONTEXT_MENU_OPEN.get() {
                panel_close();
            }
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            if PANEL_OPEN.get() == PN_START {
                start_context_menu(h, lp_x(lp), lp_y(lp));
                return LRESULT(0);
            }
        }
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            if PANEL_OPEN.get() == PN_START && (key == VK_APPS.0 || (key == VK_F10.0 && shift)) {
                start_context_menu(h, -1, -1);
                return LRESULT(0);
            }
            if (PANEL_OPEN.get() == PN_START && start_key(wp.0 as i32)) || contents::page_key(key) {
                if key == VK_TAB.0 {
                    aether_core::walk::took(); // from one text box to the next, or a completed command
                }
                w12_invalidate(h, None, false);
            } else if key == VK_ESCAPE.0 {
                panel_close();
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if PANEL_OPEN.get() == PN_START {
                start_char(wp.0 as u16);
                w12_invalidate(h, None, false);
            } else if contents::page_char(wp.0 as u16) {
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !with(|s| std::mem::replace(&mut s.tracking, true)) {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
            }
            let x = lp_x(lp);
            let y = lp_y(lp);
            if with(|s| s.resize.is_some()) {
                start_resize_apply(h);
                return LRESULT(0);
            }
            if PAN_DRAG.get() {
                drag(x);
            }
            let hit = pan_hit_at(x, y);
            if PANEL_OPEN.get() == PN_START && crate::features::start::start_pin_drag_move(x, y, hit) {
                w12_invalidate(h, None, false);
                return LRESULT(0);
            }
            if hit != PAN_HOV.get() {
                PAN_HOV.set(hit);
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|s| s.tracking = false);
            if PAN_HOV.get() != -1 {
                PAN_HOV.set(-1);
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            // Ensure clicking anywhere inside Start / Quick Settings (especially the search box)
            // reclaims keyboard focus if Windows previously withheld foreground activation.
            if GetForegroundWindow() != h {
                let _ = SetForegroundWindow(h);
            }
            let _ = SetFocus(Some(h));
            let x = lp_x(lp);
            let y = lp_y(lp);
            let edges = start_edge_mask(h, x, y);
            if edges != 0 {
                let mut pt = POINT::default();
                let mut rc = RECT::default();
                if GetCursorPos(&mut pt).is_ok() && GetWindowRect(h, &mut rc).is_ok() {
                    let m2 = margin() * 2;
                    let size = ((rc.right - rc.left - m2).max(s(560.0)), (rc.bottom - rc.top - m2).max(s(480.0)));
                    with(|st| st.resize = Some(Resize { edges, at: (pt.x, pt.y), size, top: rc.top + margin() }));
                    SetCapture(h);
                    return LRESULT(0);
                }
            }
            let down = pan_hit_at(x, y);
            panel_area::press(down);
            if PANEL_OPEN.get() == PN_START
                && down >= PAN_ID_START_PIN
                && down < PAN_ID_START_PIN + MAXAPPS
            {
                crate::features::start::start_pin_drag_down(down - PAN_ID_START_PIN, x, y);
                SetCapture(h);
            }
            if down == PAN_ID_VOL_TRACK
                || down == PAN_ID_BRI_TRACK
                || quick_settings::pages::is_drag_id(down)
            {
                PAN_DRAG.set(true);
                SetCapture(h);
                drag(x);
            }
            if PANEL_OPEN.get() == PN_QS && quick_settings::is_tile(down) {
                // ~350ms hold opens Quick Settings sub-page in-place (Part F1).
                SetTimer(Some(h), 2, 350, None);
            }
            w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = lp_x(lp);
            let y = lp_y(lp);
            if with(|s| s.resize.take()).is_some() {
                let _ = ReleaseCapture();
                let mut rc = RECT::default();
                if GetClientRect(h, &mut rc).is_ok() {
                    let m2 = margin() * 2;
                    let scale = sf(1.0).max(0.5);
                    let w_dip = (((rc.right - rc.left - m2) as f32) / scale).round() as i32;
                    let h_dip = (((rc.bottom - rc.top - m2) as f32) / scale).round() as i32;
                    let _ = ini_write("shell", "startW", &w_dip.clamp(560, 1120).to_string());
                    let _ = ini_write("shell", "startH", &h_dip.clamp(480, 900).to_string());
                    let off = (with(|s| s.off) as f32 / scale).round() as i32;
                    let _ = ini_write("shell", "startY", &off.to_string());
                }
                return LRESULT(0);
            }
            // released within 0.35 seconds: a normal tap
            let _ = KillTimer(Some(h), 2);
            if PAN_DRAG.get() {
                PAN_DRAG.set(false);
                let _ = ReleaseCapture();
                if PANEL_OPEN.get() == PN_QS {
                    quick_settings::drag_end();
                }
            }
            let hit = pan_hit_at(x, y);
            let down = panel_area::release();
            if PANEL_OPEN.get() == PN_START && crate::features::start::start_pin_drag_active() {
                // First the drop: letting go of the mouse sends WM_CAPTURECHANGED, which ends a drag without one.
                let dropped = crate::features::start::start_pin_drag_up(hit);
                let _ = ReleaseCapture();
                if dropped {
                    w12_invalidate(h, None, false);
                    return LRESULT(0);
                }
            }
            if panel_area::is_click(down, hit) {
                contents::activate(hit); // may close the panel
            }
            if PANEL_OPEN.get() >= 0 {
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED if lp.0 != h.0 as isize => {
            // Taken by something else while a slider, an edge or a pin was dragged: the next move must not change it any more.
            // When the window let go itself, all of them are over already.
            with(|s| s.resize = None);
            if crate::features::start::start_pin_drag_cancel() {
                w12_invalidate(h, None, false);
            }
            if PAN_DRAG.replace(false) {
                if PANEL_OPEN.get() == PN_QS {
                    quick_settings::drag_end();
                }
                panel_area::release();
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = wheel_delta(wp);
            // screen coordinates become client coordinates
            let mut pt = POINT { x: lp_x(lp), y: lp_y(lp) };
            let _ = ScreenToClient(h, &mut pt);
            if contents::wheel(delta, pt.y - margin()) {
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_W12_BRI => {
            contents::brightness(wp, lp);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if PANEL_OPEN.get() == PN_START {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() && ScreenToClient(h, &mut pt).as_bool() {
                    let mask = with(|s| s.resize.map(|r| r.edges)).unwrap_or_else(|| start_edge_mask(h, pt.x, pt.y));
                    if mask != 0 {
                        let cid = match mask {
                            LEFT | RIGHT => IDC_SIZEWE,
                            TOP | BOTTOM => IDC_SIZENS,
                            NW | SE => IDC_SIZENWSE,
                            _ => IDC_SIZENESW,
                        };
                        if let Ok(cur) = LoadCursorW(None, cid) {
                            let _ = SetCursor(Some(cur));
                            return LRESULT(1);
                        }
                    }
                }
            }
            if (lp.0 & 0xFFFF) == HTCLIENT as isize && PAN_HOV.get() >= 0 {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    let _ = SetCursor(Some(cur));
                }
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}
