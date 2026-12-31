//! The bar with layouts at the top of the screen while a window is dragged, and the preview of where it will go.

use std::ffi::c_void;
use std::mem::size_of;
use aether_shell_rt::bar::layer_present;
use aether_shell_rt::drawing::{BR, MEMDC, RT, TF_XSC, ensure_mem, fill_rr, rf, rgba, set_color, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{HI, s, sf};
use aether_shell_rt::window_identity::is_task_window;

// The prelude doesn't export Dwm.
use super::slots::{hit_test, in_area, is_zoomed, monitor_and_frame, takes_area};
use super::groups::frac_to_rect;
use super::place::snap_to_frac;

const SNAP_BAR_CLS: PCWSTR = w!("AetherRSSnapBar");
const SNAP_PREV_CLS: PCWSTR = w!("AetherRSSnapPreview");
const T_SNAP_DRAG: usize = 0x5A01;

pub(super) struct SnapLayoutDef {
    pub(super) name: &'static str,
    pub(super) zones: &'static [(&'static str, [f32; 4])],
}

pub(super) const DRAG_LAYOUTS: &[SnapLayoutDef] = &[
    SnapLayoutDef {
        name: "Split 50 / 50",
        zones: &[
            ("Left half", [0.0, 0.0, 0.5, 1.0]),
            ("Right half", [0.5, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Split 66 / 33",
        zones: &[
            ("Left two-thirds", [0.0, 0.0, 2.0 / 3.0, 1.0]),
            ("Right third", [2.0 / 3.0, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Three Columns",
        zones: &[
            ("Left third", [0.0, 0.0, 1.0 / 3.0, 1.0]),
            ("Center third", [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0]),
            ("Right third", [2.0 / 3.0, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Left + Right Split",
        zones: &[
            ("Left half", [0.0, 0.0, 0.5, 1.0]),
            ("Top right", [0.5, 0.0, 1.0, 0.5]),
            ("Bottom right", [0.5, 0.5, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Four Quadrants",
        zones: &[
            ("Top left", [0.0, 0.0, 0.5, 0.5]),
            ("Top right", [0.5, 0.0, 1.0, 0.5]),
            ("Bottom left", [0.0, 0.5, 0.5, 1.0]),
            ("Bottom right", [0.5, 0.5, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Focus Center",
        zones: &[
            ("Left quarter", [0.0, 0.0, 0.25, 1.0]),
            ("Center half", [0.25, 0.0, 0.75, 1.0]),
            ("Right quarter", [0.75, 0.0, 1.0, 1.0]),
        ],
    },
];

struct DragSnapState {
    reg: bool,
    active: bool,
    hwnd: HWND,
    bar: HWND,
    prev: HWND,
    bar_visible: bool,
    bar_rc: RECT,
    work_rc: RECT,
    mon_rc: RECT,
    hover: Option<(usize, usize)>, // (layout_idx, zone_idx)
    anim_t: f32,
    /// Its rectangle when the drag began, and whether it was in an area then.
    was: RECT,
    from_area: bool,
}

static DRAG_SNAP: SyncCell<RefCell<DragSnapState>> = SyncCell::new(RefCell::new(DragSnapState {
    reg: false,
    active: false,
    hwnd: HWND(std::ptr::null_mut()),
    bar: HWND(std::ptr::null_mut()),
    prev: HWND(std::ptr::null_mut()),
    bar_visible: false,
    bar_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    work_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    mon_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    hover: None,
    anim_t: 0.0,
    was: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    from_area: false,
}));

pub(super) fn snap_ensure_classes() {
    let mut st = DRAG_SNAP.borrow_mut();
    if st.reg {
        return;
    }
    let hi = HI.get();
    for cls in [SNAP_BAR_CLS, SNAP_PREV_CLS] {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(snap_overlay_proc);
        wc.hInstance = hi;
        wc.lpszClassName = cls;
        unsafe { RegisterClassExW(&wc) };
    }
    st.reg = true;
}

unsafe extern "system" fn snap_overlay_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TIMER && wp.0 == T_SNAP_DRAG {
        snap_drag_tick();
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn snap_bar_dims() -> (i32, i32) {
    // 6 crisp layout cards (88x52 each) + gaps + padding + caption row
    (s(612.0), s(96.0))
}

/// Compute screen-relative card rect for layout `li` and zone rect `(li, zi)` inside the Snap Bar.
fn snap_zone_local_rect(li: usize, zi: usize) -> D2D_RECT_F {
    let pad_x = sf(14.0);
    let top_y = sf(12.0);
    let card_w = sf(88.0);
    let card_h = sf(52.0);
    let gap = sf(11.0);
    let cl = pad_x + li as f32 * (card_w + gap);
    let ct = top_y;
    let pad_in = sf(4.0);
    let inner_w = card_w - pad_in * 2.0;
    let inner_h = card_h - pad_in * 2.0;
    let zgap = sf(2.5);
    let f = DRAG_LAYOUTS[li].zones[zi].1;
    let l = cl + pad_in + inner_w * f[0] + if f[0] > 0.01 { zgap * 0.5 } else { 0.0 };
    let t = ct + pad_in + inner_h * f[1] + if f[1] > 0.01 { zgap * 0.5 } else { 0.0 };
    let r = cl + pad_in + inner_w * f[2] - if f[2] < 0.99 { zgap * 0.5 } else { 0.0 };
    let b = ct + pad_in + inner_h * f[3] - if f[3] < 0.99 { zgap * 0.5 } else { 0.0 };
    rf(l, t, r, b)
}

fn snap_hit_bar(bar_rc: RECT, pt: POINT) -> Option<(usize, usize)> {
    let lx = (pt.x - bar_rc.left) as f32;
    let ly = (pt.y - bar_rc.top) as f32;
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        for zi in 0..def.zones.len() {
            let r = snap_zone_local_rect(li, zi);
            if lx >= r.left - sf(2.0) && lx <= r.right + sf(2.0) && ly >= r.top - sf(2.0) && ly <= r.bottom + sf(2.0) {
                return Some((li, zi));
            }
        }
    }
    None
}

fn snap_paint_bar(bar: HWND, wr: RECT, hover: Option<(usize, usize)>, alpha: u8) {
    let cw = (wr.right - wr.left).max(1);
    let ch = (wr.bottom - wr.top).max(1);
    if MEMDC.get().0.is_null() {
        return;
    }
    ensure_mem(cw, ch);
    let Some(rt) = RT.borrow().clone() else { return };
    let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let (fw, fh) = (cw as f32, ch as f32);

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }

    // Frosted Fluent glass pill container
    let bg = if light { rgba(248, 250, 253, 0.93) } else { rgba(28, 30, 38, 0.92) };
    let rim = if light { rgba(15, 23, 42, 0.14) } else { rgba(255, 255, 255, 0.14) };
    let card_bg = if light { rgba(15, 23, 42, 0.045) } else { rgba(255, 255, 255, 0.055) };
    let zone_idle = if light { rgba(15, 23, 42, 0.12) } else { rgba(255, 255, 255, 0.16) };
    let zone_edge = if light { rgba(15, 23, 42, 0.22) } else { rgba(255, 255, 255, 0.24) };

    fill_rr(0.0, 0.0, fw, fh, sf(14.0), bg, 1.0);
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(rim, 1.0);
        let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
            rect: rf(0.5, 0.5, fw - 0.5, fh - 0.5),
            radiusX: sf(14.0),
            radiusY: sf(14.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
    }

    let pad_x = sf(14.0);
    let top_y = sf(12.0);
    let card_w = sf(88.0);
    let card_h = sf(52.0);
    let gap = sf(11.0);
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        let cl = pad_x + li as f32 * (card_w + gap);
        let card_hot = hover.is_some_and(|(hli, _)| hli == li);
        fill_rr(cl, top_y, cl + card_w, top_y + card_h, sf(8.0), if card_hot { pal.hover } else { card_bg }, 1.0);
        if card_hot {
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(pal.accent, 0.45);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cl + 0.5, top_y + 0.5, cl + card_w - 0.5, top_y + card_h - 0.5),
                    radiusX: sf(8.0),
                    radiusY: sf(8.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
        for zi in 0..def.zones.len() {
            let zr = snap_zone_local_rect(li, zi);
            let is_hot = hover == Some((li, zi));
            let fill = if is_hot { pal.accent } else { zone_idle };
            fill_rr(zr.left, zr.top, zr.right, zr.bottom, sf(4.5), fill, if is_hot { 0.94 } else { 1.0 });
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(if is_hot { rgba(255, 255, 255, 0.55) } else { zone_edge }, 1.0);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(zr.left + 0.5, zr.top + 0.5, zr.right - 0.5, zr.bottom - 0.5),
                    radiusX: sf(4.5),
                    radiusY: sf(4.5),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
    }

    let caption = match hover {
        Some((li, zi)) => format!("{}  \u{00B7}  {}", DRAG_LAYOUTS[li].name, DRAG_LAYOUTS[li].zones[zi].0),
        None => "Drag onto a layout zone to snap window".to_string(),
    };
    text(
        &caption,
        TF_XSC.borrow().as_ref(),
        sf(12.0),
        top_y + card_h + sf(4.0),
        fw - sf(12.0),
        fh - sf(4.0),
        if hover.is_some() { pal.text } else { pal.sub },
        1.0,
    );

    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(bar, &wr, alpha);
}

pub(super) fn snap_paint_preview(prev: HWND, wr: RECT) {
    let cw = (wr.right - wr.left).max(1);
    let ch = (wr.bottom - wr.top).max(1);
    if MEMDC.get().0.is_null() {
        return;
    }
    ensure_mem(cw, ch);
    let Some(rt) = RT.borrow().clone() else { return };
    let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let (fw, fh) = (cw as f32, ch as f32);
    let inset = sf(6.0);

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    fill_rr(
        inset,
        inset,
        fw - inset,
        fh - inset,
        sf(12.0),
        D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.22 },
        1.0,
    );
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(pal.accent, 0.85);
        let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
            rect: rf(inset + 1.0, inset + 1.0, fw - inset - 1.0, fh - inset - 1.0),
            radiusX: sf(12.0),
            radiusY: sf(12.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, sf(2.0), None) };
    }
    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(prev, &wr, 235);
}

/// Reset the overlay flags and return the handles to hide. Callers pass them to
/// `snap_hide_windows` after dropping the `DRAG_SNAP` borrow, since ShowWindow sends messages.
fn snap_reset_overlays(st: &mut DragSnapState) -> (HWND, HWND) {
    st.bar_visible = false;
    st.hover = None;
    st.anim_t = 0.0;
    (st.bar, st.prev)
}

fn snap_hide_windows(bar: HWND, prev: HWND) {
    if !bar.0.is_null() {
        unsafe {
            let _ = ShowWindow(bar, SW_HIDE);
        }
    }
    if !prev.0.is_null() {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
}

/// Create the overlay windows that do not exist yet and return `(bar, prev)`.
/// No `DRAG_SNAP` borrow may be held here: CreateWindowExW sends messages synchronously.
pub(super) fn snap_ensure_windows() -> (HWND, HWND) {
    let hi = HI.get();
    let (mut bar, mut prev) = {
        let st = DRAG_SNAP.borrow();
        (st.bar, st.prev)
    };
    if prev.0.is_null() {
        prev = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                SNAP_PREV_CLS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hi),
                None,
            )
            .unwrap_or_default()
        };
    }
    if bar.0.is_null() {
        bar = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                SNAP_BAR_CLS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hi),
                None,
            )
            .unwrap_or_default()
        };
    }
    {
        let mut st = DRAG_SNAP.borrow_mut();
        st.bar = bar;
        st.prev = prev;
    }
    (bar, prev)
}

fn snap_drag_tick() {
    let (active, drag_h, bar_h) = {
        let st = DRAG_SNAP.borrow();
        (st.active, st.hwnd, st.bar)
    };
    if !active || drag_h.0.is_null() {
        return;
    }
    // Check if mouse button was released (fallback in case MOVESIZEEND arrived late or dropped).
    let lbtn_down = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) } < 0;
    if !lbtn_down {
        snap_drag_end(drag_h);
        return;
    }

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let mon = mi.rcMonitor;
    let work = mi.rcWork;
    let (bw, bh) = snap_bar_dims();
    let bx = mon.left + ((mon.right - mon.left) - bw) / 2;
    let target_by = mon.top + s(8.0);

    let mut st = DRAG_SNAP.borrow_mut();
    st.mon_rc = mon;
    st.work_rc = work;
    let near_top = pt.y <= mon.top + s(20.0) && pt.x >= mon.left + s(60.0) && pt.x <= mon.right - s(60.0);
    let keep_open = st.bar_visible
        && pt.y <= target_by + bh + s(40.0)
        && pt.x >= bx - s(60.0)
        && pt.x <= bx + bw + s(60.0);

    if near_top || keep_open {
        let was_vis = st.bar_visible;
        st.bar_visible = true;
        st.anim_t = (st.anim_t + 0.18).min(1.0);
        let ease = 1.0 - (1.0 - st.anim_t).powi(3);
        let cur_y = target_by - ((1.0 - ease) * sf(18.0)).round() as i32;
        let bar_rc = RECT { left: bx, top: cur_y, right: bx + bw, bottom: cur_y + bh };
        st.bar_rc = bar_rc;

        let new_hover = snap_hit_bar(RECT { left: bx, top: target_by, right: bx + bw, bottom: target_by + bh }, pt);
        let hov_changed = new_hover != st.hover;
        st.hover = new_hover;
        let alpha = (ease * 255.0).round().clamp(40.0, 255.0) as u8;
        let prev_h = st.prev;
        drop(st);

        if !was_vis {
            aether_shell_rt::notch::step_aside(Some(RECT { top: mon.top, ..bar_rc }));
            unsafe {
                let _ = ShowWindow(bar_h, SW_SHOWNOACTIVATE);
            }
        }
        snap_paint_bar(bar_h, bar_rc, new_hover, alpha);
        unsafe {
            let _ = SetWindowPos(bar_h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }

        if hov_changed || !was_vis {
            if let Some((li, zi)) = new_hover {
                let f = DRAG_LAYOUTS[li].zones[zi].1;
                let ww = (work.right - work.left) as f32;
                let hh = (work.bottom - work.top) as f32;
                let prc = RECT {
                    left: work.left + (ww * f[0]).round() as i32,
                    top: work.top + (hh * f[1]).round() as i32,
                    right: work.left + (ww * f[2]).round() as i32,
                    bottom: work.top + (hh * f[3]).round() as i32,
                };
                unsafe {
                    let _ = ShowWindow(prev_h, SW_SHOWNOACTIVATE);
                }
                snap_paint_preview(prev_h, prc);
                unsafe {
                    // Place preview directly behind the dragged window so user sees both dragged app and target zone.
                    let _ = SetWindowPos(prev_h, Some(drag_h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            } else if !prev_h.0.is_null() {
                unsafe {
                    let _ = ShowWindow(prev_h, SW_HIDE);
                }
            }
        }
    } else if st.bar_visible {
        let (bar, prev) = snap_reset_overlays(&mut st);
        drop(st);
        snap_hide_windows(bar, prev);
        aether_shell_rt::notch::step_aside(None);
    }
}

/// Start monitoring window drag (`EVENT_SYSTEM_MOVESIZESTART`) to show the top Snap Layouts Bar.
pub fn snap_drag_start(w: HWND) {
    aether_core::motion::cancel_glide(w);
    if !SHELL_MODE.get() || w.0.is_null() || !is_task_window(w) {
        return;
    }
    if !takes_area(w) {
        return;
    }
    let (mut pt, mut was) = (POINT::default(), RECT::default());
    // SAFETY: both outputs are ours.
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = GetWindowRect(w, &mut was);
    }
    // Pulling at an edge changes its size: that is no reason to offer layouts, not even at the top of the screen.
    if hit_test(w, pt).is_some_and(|ht| (HTLEFT..=HTBOTTOMRIGHT).contains(&ht)) {
        return;
    }
    let from_area = in_area(w).is_some();
    snap_ensure_classes();
    let (bar_h, _) = snap_ensure_windows();
    let (old_bar, old_prev) = {
        let mut st = DRAG_SNAP.borrow_mut();
        st.active = true;
        st.hwnd = w;
        (st.was, st.from_area) = (was, from_area);
        snap_reset_overlays(&mut st)
    };
    snap_hide_windows(old_bar, old_prev);
    if !bar_h.0.is_null() {
        aether_core::anim::beat(bar_h, T_SNAP_DRAG);
    }
}

/// Finish window drag (`EVENT_SYSTEM_MOVESIZEEND` or mouse release): if dropped over a Snap Layouts zone,
/// snap the window precisely into that zone and restack its snap siblings!
pub fn snap_drag_end(w: HWND) {
    let (drag_h, bar_h, drop_target, hide_bar, hide_prev, was) = {
        let mut st = DRAG_SNAP.borrow_mut();
        if !st.active {
            return;
        }
        let target = if st.bar_visible {
            st.hover.map(|(li, zi)| (DRAG_LAYOUTS[li].zones[zi].1, st.work_rc))
        } else {
            None
        };
        let dh = if !w.0.is_null() && w == st.hwnd { w } else { st.hwnd };
        st.active = false;
        st.hwnd = HWND(std::ptr::null_mut());
        let (hb, hp) = snap_reset_overlays(&mut st);
        (dh, hb, target, hb, hp, st.from_area.then_some(st.was))
    };
    aether_shell_rt::notch::step_aside(None);
    snap_hide_windows(hide_bar, hide_prev);
    if !bar_h.0.is_null() {
        aether_core::anim::beat_end(bar_h, T_SNAP_DRAG);
    }
    if let Some((frac, work)) = drop_target {
        if !drag_h.0.is_null() && unsafe { IsWindow(Some(drag_h)) }.as_bool() {
            // The frame inset is read here, not in the thread below (the glide state is per thread), and before
            // the snap (reading it finishes a running glide, which would skip the animation).
            let inset = monitor_and_frame(drag_h)
                .map(|(_, wr, fr)| [fr.left - wr.left, fr.top - wr.top, wr.right - fr.right, wr.bottom - fr.bottom])
                .unwrap_or([0; 4]);
            snap_to_frac(drag_h, work, frac);
            // Guard against Windows's own top-edge drag-maximize firing immediately after MOVESIZEEND.
            let raw = drag_h.0 as isize;
            aether_core::background::aside("snap-settle", move || {
                std::thread::sleep(std::time::Duration::from_millis(40));
                let hw = HWND(raw as *mut c_void);
                if unsafe { IsWindow(Some(hw)) }.as_bool() && is_zoomed(hw) {
                    unsafe {
                        let _ = ShowWindow(hw, SW_RESTORE);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(16));
                    let z = frac_to_rect([work.left, work.top, work.right, work.bottom], frac);
                    let mut rc = RECT { left: z[0], top: z[1], right: z[2], bottom: z[3] };
                    rc.left -= inset[0];
                    rc.top -= inset[1];
                    rc.right += inset[2];
                    rc.bottom += inset[3];
                    unsafe {
                        let _ = SetWindowPos(
                            hw,
                            Some(HWND_TOP),
                            rc.left,
                            rc.top,
                            (rc.right - rc.left).max(160),
                            (rc.bottom - rc.top).max(120),
                            SWP_NOACTIVATE,
                        );
                    }
                }
            });
        }
    } else if let Some(was) = was {
        super::place::dragged_out(drag_h, was);
    }
}

/// Is a window dragged with the bar open?
pub(super) fn dragging() -> bool {
    DRAG_SNAP.borrow().active
}

/// The window that shows where a dropped window will go; the layouts over a maximize button use it too.
pub(super) fn preview_window() -> HWND {
    DRAG_SNAP.borrow().prev
}
