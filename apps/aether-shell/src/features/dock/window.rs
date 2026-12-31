//! The window procedure of the taskbar.

use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::bar::{
    HOT, ITEMS, IT_APP, IT_START, IT_VOL, MAXITEMS, MAXPILLS, MODE_SEGMENTED, NBOTTOM, NITEMS, P_TOP, WG_HOVER, WG_MODE,
    WG_PILL,
};
use aether_shell_rt::drawing::create_formats;
use aether_shell_rt::ids::WM_W12_RENDER;
use aether_shell_rt::mica::mica_moved;
use aether_shell_rt::prefs::MODE;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::reload_icons;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::widgets::{wg_down, wg_drag, wg_in_grip, wg_menu, wg_step, wg_up, widget_click};
use aether_shell_rt::win::{DPI, s, sf, w12_invalidate};
use crate::features::dock::state::{DOCK_HX, DRAG_CAND, DRAG_ITEM, DRAG_ON, TRACKING};
use crate::shell::points::{lp_x, lp_y};

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// The DPI changed: make formats, icons, layout and app bar position again.
fn on_dpi(dpi: i32) {
    if dpi <= 0 || dpi == DPI.get() {
        return;
    }
    DPI.set(dpi);
    create_formats();
    reload_icons();
    super::menus::menu_icons();
    super::place::relayout();
    super::room::app_bar_set_pos_force();
    crate::shell::notch::notch_ensure();
}

// GET_WHEEL_DELTA_WPARAM: the signed wheel delta from HIWORD(wp).
fn wp_hi_signed(wp: WPARAM) -> i32 {
    ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

// Left/top inclusive, right/bottom exclusive.
fn point_in_rect(pt: POINT, rc: &RECT) -> bool {
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

/// window procedure of the pills (dock, top pills, widgets). `GWLP_USERDATA` = the pill's index.
pub unsafe extern "system" fn pill_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        mica_moved(h, lp); // a widget was moved: its glass shows another part of the wallpaper
    }
    let mut pi = GetWindowLongPtrW(h, GWLP_USERDATA) as i32;
    if pi < 0 || pi >= MAXPILLS {
        pi = 0;
    }
    match m {
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                return LRESULT(0);
            }
        }
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => crate::shell::widgets::stage_watch(m, lp),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp), // the acrylic material stays "active"
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_GETMINMAXINFO => {
            let mm = lp.0 as *mut MINMAXINFO;
            (*mm).ptMinTrackSize.x = 1;
            (*mm).ptMinTrackSize.y = 1;
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            // layered window: drawn through WM_W12_RENDER
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            super::render::render_pill(h, pi);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if (pi == 0 && crate::features::bar_place::dock_look())
                || (pi < NBOTTOM && (MODE.get() == MODE_SEGMENTED || aether_shell_rt::prefs::BAR_ZOOM.get() > 0))
            {
                // Track live cursor coordinate along the taskbar for rim shine and the wave.
                let nx = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)) as f32;
                let hx = DOCK_HX.get();
                let hp = crate::features::dock::state::DOCK_HPILL.get();
                if hp != pi || hx < 0.0 || (nx - hx).abs() > sf(1.0) {
                    crate::features::dock::state::DOCK_HPILL.set(pi);
                    DOCK_HX.set(nx);
                    if aether_shell_rt::prefs::BAR_ZOOM.get() == 2 {
                        super::anim::start_anim();
                    }
                    let _ = w12_invalidate(h, None, false);
                }
            }
            let mut tr = TRACKING.get();
            // On the picture of the desktop the stage says when the mouse leaves.
            if !tr[pi as usize] && !crate::shell::widgets::stage_on() {
                let mut t: TRACKMOUSEEVENT = std::mem::zeroed();
                t.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                t.dwFlags = TME_LEAVE;
                t.hwndTrack = h;
                let _ = TrackMouseEvent(&mut t);
                tr[pi as usize] = true;
                TRACKING.set(tr);
            }
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // widget: hover (its size handle appears), move, or resize
                if WG_HOVER.get() != pi {
                    WG_HOVER.set(pi);
                    let _ = w12_invalidate(h, None, false);
                }
                if wp.0 & (MK_LBUTTON.0 as usize) != 0 {
                    wg_drag(pi);
                }
                return LRESULT(0);
            }
            if DRAG_CAND.get() && (wp.0 & (MK_LBUTTON.0 as usize)) != 0 && super::drag::DRAG_PILL.get() == pi {
                // dragging a program
                let mx = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp));
                if !DRAG_ON.get() && (mx - super::drag::DRAG_DOWN_X.get()).abs() > s(6.0) {
                    DRAG_ON.set(true);
                    HOT.set(-1);
                    super::tooltip::tip_hide();
                }
                if DRAG_ON.get() {
                    super::drag::DRAG_X.set(mx);
                    let nslots = super::drag::NSLOTS.get().clamp(0, MAXITEMS);
                    let slots = super::drag::SLOTS.get();
                    let mut best = 1e9f32;
                    {
                        let items = ITEMS.borrow();
                        for si in 0..nslots {
                            if let Some(it) = items.get(slots[si as usize] as usize) {
                                let d = (it.x + it.w / 2.0 - mx as f32).abs();
                                if d < best {
                                    best = d;
                                    super::drag::DRAG_TO.set(si);
                                }
                            }
                        }
                    }
                    // the held icon follows the pointer; values are worked out first, so that nothing stays borrowed
                    let di = DRAG_ITEM.get();
                    let tx = super::drag::drag_target_x(di);
                    if di >= 0 {
                        if let Some(it) = ITEMS.borrow_mut().get_mut(di as usize) {
                            it.dx = tx;
                        }
                    }
                    let _ = w12_invalidate(h, None, false);
                    let _ = UpdateWindow(h);
                    super::anim::start_anim();
                    return LRESULT(0);
                }
            }
            let hit = super::clicks::hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            if hit != HOT.get() {
                HOT.set(hit);
                super::anim::start_anim();
                if !crate::shell::widgets::stage_on() {
                    super::tooltip::tip_hover(hit);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut tr = TRACKING.get();
            tr[pi as usize] = false;
            TRACKING.set(tr);
            if WG_HOVER.get() == pi {
                WG_HOVER.set(-1);
                let _ = w12_invalidate(h, None, false);
            }
            if crate::features::dock::state::DOCK_HPILL.get() == pi && DOCK_HX.get() >= 0.0 {
                crate::features::dock::state::DOCK_HPILL.set(-1);
                DOCK_HX.set(-1.0);
                if aether_shell_rt::prefs::BAR_ZOOM.get() == 2 {
                    super::anim::start_anim();
                }
                let _ = w12_invalidate(h, None, false);
            }
            let hot = HOT.get();
            if hot >= 0 && hot < NITEMS.get() && ITEMS.borrow().get(hot as usize).map_or(false, |it| it.pill == pi) {
                HOT.set(-1);
                super::anim::start_anim();
                super::tooltip::tip_hide();
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // widget: maybe a move or resize; a plain click is decided when the button is released
                if m == WM_LBUTTONDOWN {
                    super::tooltip::tip_hide();
                    wg_down(h, pi, lp_x(lp), lp_y(lp));
                }
                return LRESULT(0);
            }
            if m == WM_LBUTTONDOWN && crate::shell::widgets::bar_edit_down(pi, lp_x(lp), lp_y(lp)) {
                return LRESULT(0);
            }
            let pressed = super::clicks::hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            super::pills::PRESSED.set(pressed);
            DRAG_CAND.set(false);
            DRAG_ON.set(false);
            let pressed_is_app = pressed >= 0 && ITEMS.borrow().get(pressed as usize).map_or(false, |it| it.ty == IT_APP);
            if m == WM_LBUTTONDOWN && pi < NBOTTOM && pressed_is_app {
                // maybe dragging a program's icon: collect the program slots of this pill
                DRAG_CAND.set(true);
                DRAG_ITEM.set(pressed);
                super::drag::DRAG_PILL.set(pi);
                let at = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp));
                super::drag::DRAG_DOWN_X.set(at);
                super::drag::DRAG_X.set(at);
                let mut slots = [0i32; MAXITEMS as usize];
                let mut n = 0i32;
                let mut from = -1i32;
                {
                    let items = ITEMS.borrow();
                    let nitems = NITEMS.get().clamp(0, MAXITEMS) as usize;
                    for (i, it) in items.iter().enumerate().take(nitems) {
                        if it.pill == pi && it.ty == IT_APP {
                            if i as i32 == pressed {
                                from = n;
                            }
                            slots[n as usize] = i as i32;
                            n += 1;
                        }
                    }
                }
                super::drag::NSLOTS.set(n);
                super::drag::SLOTS.set(slots);
                if from >= 0 {
                    super::drag::DRAG_FROM.set(from);
                }
                super::drag::DRAG_TO.set(super::drag::DRAG_FROM.get());
            }
            crate::shell::widgets::edit_capture(h);
            super::tooltip::tip_hide();
            let _ = w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                if m != WM_LBUTTONUP || WG_PILL.get() != pi {
                    return LRESULT(0);
                }
                let moved = wg_up();
                let _ = w12_invalidate(h, None, false);
                let pt = POINT { x: lp_x(lp), y: lp_y(lp) };
                let mut rc: RECT = std::mem::zeroed();
                let _ = GetClientRect(h, &mut rc);
                let sc = crate::features::bar_place::wg_scale(pi); // the widget's click box in basic coordinates (before scaling)
                if !moved && point_in_rect(pt, &rc) {
                    widget_click(pi, (pt.x as f32 / sc) as i32, (pt.y as f32 / sc) as i32);
                }
                return LRESULT(0);
            }
            if DRAG_ON.get() && m == WM_LBUTTONUP {
                // released after dragging: save the order, no click
                DRAG_ON.set(false);
                DRAG_CAND.set(false);
                super::pills::PRESSED.set(-1);
                let _ = ReleaseCapture();
                super::drag::finish_drag();
                return LRESULT(0);
            }
            DRAG_CAND.set(false);
            let pt = POINT { x: lp_x(lp), y: lp_y(lp) };
            let hit = super::clicks::hit_item(pi, crate::features::bar_place::along(pi, pt.x, pt.y));
            let pr = super::pills::PRESSED.get();
            super::pills::PRESSED.set(-1);
            let _ = ReleaseCapture();
            let _ = w12_invalidate(h, None, false);
            let mut rc: RECT = std::mem::zeroed();
            let _ = GetClientRect(h, &mut rc);
            // While the desktop is being arranged nothing is opened.
            if hit >= 0 && hit == pr && point_in_rect(pt, &rc) && !crate::shell::widgets::wg_is_edit_mode() {
                super::clicks::activate_item(hit, m == WM_MBUTTONUP);
            } else if hit < 0 && pr < 0 && m == WM_LBUTTONUP && point_in_rect(pt, &rc) {
                super::clicks::click_at_end(pi, crate::features::bar_place::along(pi, pt.x, pt.y));
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let hit = super::clicks::hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            super::tooltip::tip_hide();
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                wg_menu(h, pi, pt); // widget: size, position, then the shell menu
                return LRESULT(0);
            }
            if crate::shell::widgets::bar_edit_menu(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp))) {
                return LRESULT(0);
            }
            let (ty, app) = if hit >= 0 {
                ITEMS.borrow().get(hit as usize).map_or((-1, -1), |it| (it.ty, it.app))
            } else {
                (-1, -1)
            };
            if ty == IT_APP {
                let of_window = super::clicks::held(VK_SHIFT) && super::clicks::window_menu(app, pt);
                if !of_window {
                    super::menus::app_menu(h, pt, app);
                }
            } else if ty == aether_shell_rt::bar::IT_PRINTER {
                crate::features::printers::menu(pt.x, pt.y, true);
            } else if ty == IT_START && SHELL_MODE.get() {
                crate::features::winx::menu(Some(h)); // shell mode: the Win+X menu above Start
            } else {
                super::menus::main_menu(h, pt, pi >= P_TOP);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            // widget: resize pointer over the handle, move pointer while moving
            if crate::features::bar_place::wg_idx(pi) >= 0 && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let mut c = crate::shell::widgets::edit_cursor();
                let _ = ScreenToClient(h, &mut c);
                let grip = if WG_PILL.get() == pi { WG_MODE.get() >= 3 } else { wg_in_grip(h, c.x, c.y) };
                let cur = if grip {
                    Some(IDC_SIZENWSE)
                } else if WG_PILL.get() == pi && WG_MODE.get() == 2 {
                    Some(IDC_SIZEALL)
                } else {
                    None
                };
                if let Some(cur) = cur {
                    if let Ok(hc) = LoadCursorW(None, cur) {
                        SetCursor(Some(hc));
                    }
                    return LRESULT(1); // TRUE
                }
            }
        }
        WM_CAPTURECHANGED => {
            // the capture was lost during a drag (e.g. Alt+Tab): end it and keep the last position
            if WG_PILL.get() == pi && WG_MODE.get() != 0 {
                wg_up();
            }
        }
        WM_MOUSEWHEEL => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // Ctrl + wheel: makes a widget larger or smaller
                if (wp.0 & 0xFFFF) & (MK_CONTROL.0 as usize) != 0 {
                    wg_step(pi, if wp_hi_signed(wp) > 0 { 0.1 } else { -0.1 });
                }
                return LRESULT(0);
            }
            let mut pt = POINT { x: lp_x(lp), y: lp_y(lp) };
            let _ = ScreenToClient(h, &mut pt);
            let hit = super::clicks::hit_item(pi, crate::features::bar_place::along(pi, pt.x, pt.y));
            let ty = usize::try_from(hit).ok().and_then(|i| ITEMS.borrow().get(i).map(|it| it.ty));
            if ty == Some(aether_shell_rt::bar::IT_DESKS) {
                crate::features::switcher::desktops::vd_wheel(wp_hi_signed(wp));
            }
            if ty == Some(IT_VOL) {
                let d = wp_hi_signed(wp);
                let n = d.unsigned_abs() / WHEEL_DELTA;
                for _ in 0..n.max(1) {
                    // Through the shell (not send_keys), so that Windows' own volume display doesn't appear
                    crate::shell::volume_keys::vol_wheel_post(d > 0);
                }
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            on_dpi(((wp.0 >> 16) & 0xFFFF) as i32); // HIWORD(wp) = the new DPI
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}
