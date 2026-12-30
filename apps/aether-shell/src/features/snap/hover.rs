//! The layouts that open over a window's maximize button.

use std::mem::size_of;
use aether_shell_rt::bar::{PANEL_OPEN, layer_present};
use aether_shell_rt::drawing::{BR, MEMDC, RT, TF_XSC, ensure_mem, fill_rr, rf, rgba, set_color, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{HI, MSG, kill_timer, s, sf};
use aether_shell_rt::window_identity::is_task_window;

// The prelude doesn't export Dwm.
use super::slots::is_iconic;
use super::place::snap_to_frac;
use super::drag::{
    dragging, preview_window, DRAG_LAYOUTS, snap_ensure_classes, snap_ensure_windows, snap_paint_preview,
};

const SNAP_FLY_CLS: PCWSTR = w!("AetherRSSnapFlyout");
const SNAP_FLY_DWELL_MS: u128 = 350;

struct SnapFlyoutState {
    reg: bool,
    hwnd: HWND,
    visible: bool,
    target: HWND,
    work_rc: RECT,
    fly_rc: RECT,
    anchor_pt: POINT,
    pinned_by_key: bool,
    hover: Option<(usize, usize)>,
    // Maximize button hover dwell tracker (0% CPU outside top-right 160x56 px corner).
    dwell_hwnd: HWND,
    dwell_since: Option<std::time::Instant>,
    last_cursor: POINT,
    /// Checks in a row that found the pointer at the same place.
    still: u32,
    /// The checks have stopped until the mouse moves.
    asleep: bool,
    cooldown_until: Option<std::time::Instant>,
}

static SNAP_FLY: SyncCell<RefCell<SnapFlyoutState>> = SyncCell::new(RefCell::new(SnapFlyoutState {
    reg: false,
    hwnd: HWND(std::ptr::null_mut()),
    visible: false,
    target: HWND(std::ptr::null_mut()),
    work_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    fly_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    anchor_pt: POINT { x: 0, y: 0 },
    pinned_by_key: false,
    hover: None,
    dwell_hwnd: HWND(std::ptr::null_mut()),
    dwell_since: None,
    last_cursor: POINT { x: i32::MIN, y: i32::MIN },
    still: 0,
    asleep: false,
    cooldown_until: None,
}));

fn snap_fly_dims() -> (i32, i32) {
    // 2 rows x 3 columns of layout cards + caption bar at bottom.
    let w = s(14.0 * 2.0 + 3.0 * 90.0 + 2.0 * 10.0);
    let h = s(12.0 + 2.0 * 54.0 + 10.0 + 26.0);
    (w, h)
}

fn snap_fly_card_rect(li: usize) -> D2D_RECT_F {
    let col = (li % 3) as f32;
    let row = (li / 3) as f32;
    let pad_x = sf(14.0);
    let pad_y = sf(12.0);
    let cw = sf(90.0);
    let ch = sf(54.0);
    let gap = sf(10.0);
    let l = pad_x + col * (cw + gap);
    let t = pad_y + row * (ch + gap);
    rf(l, t, l + cw, t + ch)
}

fn snap_fly_zone_rect(li: usize, zi: usize) -> D2D_RECT_F {
    let card = snap_fly_card_rect(li);
    let pad = sf(4.5);
    let gap = sf(3.0);
    let iw = (card.right - card.left) - pad * 2.0;
    let ih = (card.bottom - card.top) - pad * 2.0;
    let f = DRAG_LAYOUTS[li].zones[zi].1;
    let mut l = card.left + pad + iw * f[0];
    let mut t = card.top + pad + ih * f[1];
    let mut r = card.left + pad + iw * f[2];
    let mut b = card.top + pad + ih * f[3];
    if f[0] > 0.01 { l += gap * 0.5; }
    if f[2] < 0.99 { r -= gap * 0.5; }
    if f[1] > 0.01 { t += gap * 0.5; }
    if f[3] < 0.99 { b -= gap * 0.5; }
    rf(l, t, r, b)
}

fn snap_fly_hit_local(lx: f32, ly: f32) -> Option<(usize, usize)> {
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        for zi in 0..def.zones.len() {
            let zr = snap_fly_zone_rect(li, zi);
            if lx >= zr.left - sf(2.0) && lx <= zr.right + sf(2.0)
                && ly >= zr.top - sf(2.0) && ly <= zr.bottom + sf(2.0)
            {
                return Some((li, zi));
            }
        }
    }
    None
}

fn snap_fly_paint(h: HWND, wr: RECT, hover: Option<(usize, usize)>) {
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

    let bg = if light { rgba(248, 250, 253, 0.96) } else { rgba(28, 30, 38, 0.96) };
    let rim = if light { rgba(15, 23, 42, 0.16) } else { rgba(255, 255, 255, 0.16) };
    let card_bg = if light { rgba(15, 23, 42, 0.045) } else { rgba(255, 255, 255, 0.055) };
    let zone_idle = if light { rgba(15, 23, 42, 0.13) } else { rgba(255, 255, 255, 0.16) };
    let zone_edge = if light { rgba(15, 23, 42, 0.24) } else { rgba(255, 255, 255, 0.26) };

    fill_rr(0.0, 0.0, fw, fh, sf(12.0), bg, 1.0);
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(rim, 1.0);
        let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
            rect: rf(0.5, 0.5, fw - 0.5, fh - 0.5),
            radiusX: sf(12.0),
            radiusY: sf(12.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
    }

    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        let cr = snap_fly_card_rect(li);
        let card_hot = hover.is_some_and(|(hli, _)| hli == li);
        fill_rr(cr.left, cr.top, cr.right, cr.bottom, sf(7.0), if card_hot { pal.hover } else { card_bg }, 1.0);
        if card_hot {
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(pal.accent, 0.5);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cr.left + 0.5, cr.top + 0.5, cr.right - 0.5, cr.bottom - 0.5),
                    radiusX: sf(7.0),
                    radiusY: sf(7.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
        for zi in 0..def.zones.len() {
            let zr = snap_fly_zone_rect(li, zi);
            let is_hot = hover == Some((li, zi));
            let fill = if is_hot { pal.accent } else { zone_idle };
            fill_rr(zr.left, zr.top, zr.right, zr.bottom, sf(4.0), fill, if is_hot { 0.95 } else { 1.0 });
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(if is_hot { rgba(255, 255, 255, 0.65) } else { zone_edge }, 1.0);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(zr.left + 0.5, zr.top + 0.5, zr.right - 0.5, zr.bottom - 0.5),
                    radiusX: sf(4.0),
                    radiusY: sf(4.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
    }

    let caption = match hover {
        Some((li, zi)) => format!("{}  \u{00B7}  {}", DRAG_LAYOUTS[li].name, DRAG_LAYOUTS[li].zones[zi].0),
        None => "Click a zone to snap window".to_string(),
    };
    text(
        &caption,
        TF_XSC.borrow().as_ref(),
        sf(12.0),
        fh - sf(24.0),
        fw - sf(12.0),
        fh - sf(4.0),
        if hover.is_some() { pal.text } else { pal.sub },
        1.0,
    );

    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(h, &wr, 255);
}

fn snap_fly_ensure_window() -> HWND {
    let existing = SNAP_FLY.borrow().hwnd;
    if !existing.0.is_null() {
        return existing;
    }
    let hi = HI.get();
    if !SNAP_FLY.borrow().reg {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(snap_fly_proc),
            hInstance: hi,
            lpszClassName: SNAP_FLY_CLS,
            hCursor: unsafe { LoadCursorW(None, IDC_HAND).unwrap_or_default() },
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }
        SNAP_FLY.borrow_mut().reg = true;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            SNAP_FLY_CLS,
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
    SNAP_FLY.borrow_mut().hwnd = hwnd;
    hwnd
}

pub fn snap_flyout_hide() {
    let (h, prev) = {
        let mut st = SNAP_FLY.borrow_mut();
        st.visible = false;
        st.hover = None;
        st.pinned_by_key = false;
        st.dwell_since = None;
        st.dwell_hwnd = HWND(std::ptr::null_mut());
        (st.hwnd, preview_window())
    };
    if !h.0.is_null() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    if !prev.0.is_null() && !dragging() {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
}

pub fn snap_flyout_open(target: HWND, anchor: POINT, by_key: bool) {
    if target.0.is_null() || !unsafe { IsWindow(Some(target)) }.as_bool() {
        return;
    }
    snap_ensure_classes();
    let (_, prev) = snap_ensure_windows();
    let h = snap_fly_ensure_window();
    if h.0.is_null() {
        return;
    }
    let hm = unsafe { MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let work = mi.rcWork;
    let (fw, fh) = snap_fly_dims();
    let mut x = anchor.x - fw + s(48.0);
    let mut y = anchor.y + s(8.0);
    x = x.clamp(work.left + s(8.0), (work.right - fw - s(8.0)).max(work.left));
    y = y.clamp(work.top + s(8.0), (work.bottom - fh - s(8.0)).max(work.top));
    let fly_rc = RECT { left: x, top: y, right: x + fw, bottom: y + fh };
    snap_hover_wake(); // the same check closes the flyout
    {
        let mut st = SNAP_FLY.borrow_mut();
        st.visible = true;
        st.target = target;
        st.work_rc = work;
        st.fly_rc = fly_rc;
        st.anchor_pt = anchor;
        st.pinned_by_key = by_key;
        st.hover = None;
    }
    if !prev.0.is_null() {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
    snap_fly_paint(h, fly_rc, None);
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn snap_fly_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            let new_hov = snap_fly_hit_local(lx, ly);
            let (changed, fly_rc, work, target) = {
                let mut st = SNAP_FLY.borrow_mut();
                let ch = st.hover != new_hov;
                st.hover = new_hov;
                (ch, st.fly_rc, st.work_rc, st.target)
            };
            if changed {
                snap_fly_paint(h, fly_rc, new_hov);
                let prev = preview_window();
                if !prev.0.is_null() {
                    if let Some((li, zi)) = new_hov {
                        let f = DRAG_LAYOUTS[li].zones[zi].1;
                        let ww = (work.right - work.left) as f32;
                        let hh = (work.bottom - work.top) as f32;
                        let prc = RECT {
                            left: work.left + (ww * f[0]).round() as i32,
                            top: work.top + (hh * f[1]).round() as i32,
                            right: work.left + (ww * f[2]).round() as i32,
                            bottom: work.top + (hh * f[3]).round() as i32,
                        };
                        snap_paint_preview(prev, prc);
                        let _ = ShowWindow(prev, SW_SHOWNOACTIVATE);
                        let _ = SetWindowPos(prev, Some(target), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    } else {
                        let _ = ShowWindow(prev, SW_HIDE);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            if msg == WM_LBUTTONUP {
                let picked = snap_fly_hit_local(lx, ly);
                let (target, work) = {
                    let mut st = SNAP_FLY.borrow_mut();
                    st.cooldown_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(700));
                    (st.target, st.work_rc)
                };
                snap_flyout_hide();
                if let Some((li, zi)) = picked {
                    let frac = DRAG_LAYOUTS[li].zones[zi].1;
                    snap_to_frac(target, work, frac);
                    crate::shell::other_windows::activate_window(target);
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Checks without movement until they stop: about two seconds, longer than the flyout needs to open.
const SNAP_HOVER_REST: u32 = 14;

/// While the pointer rests there is nothing to find, and seven checks a second would keep the processor from sleeping.
/// So they stop, and Windows says when the mouse moves again. True when they stopped.
fn snap_hover_rest(pt: Option<POINT>) -> bool {
    let rests = {
        let mut st = SNAP_FLY.borrow_mut();
        // No pointer (lock screen) counts as one that doesn't move.
        if st.visible || pt.is_some_and(|p| p != st.last_cursor) {
            st.last_cursor = pt.unwrap_or(st.last_cursor);
            st.still = 0;
        } else {
            st.still += 1;
        }
        st.still >= SNAP_HOVER_REST
    };
    if !rests || !snap_tell_mouse_moves(true) {
        return false;
    }
    SNAP_FLY.borrow_mut().asleep = true;
    kill_timer(aether_shell_rt::ids::T_SNAP_HOVER);
    true
}

/// The mouse moved, or the flyout opened: check again.
pub fn snap_hover_wake() {
    let slept = {
        let mut st = SNAP_FLY.borrow_mut();
        st.still = 0;
        std::mem::take(&mut st.asleep)
    };
    if slept {
        snap_tell_mouse_moves(false);
        aether_shell_rt::win::set_timer_loose(aether_shell_rt::ids::T_SNAP_HOVER, 140, 40);
    }
}

/// For pointers that move without a mouse message (a pen, or a program with more rights in front).
pub fn snap_hover_recheck() {
    if !SNAP_FLY.borrow().asleep {
        return;
    }
    let mut pt = POINT::default();
    // SAFETY: pt is an output parameter.
    if unsafe { GetCursorPos(&mut pt) }.is_ok() && pt != SNAP_FLY.borrow().last_cursor {
        snap_hover_wake();
    }
}

/// Ask for WM_INPUT at the shell's message window with the next mouse movement, or stop that. It is only on while the
/// pointer rests, so movements cost nothing.
fn snap_tell_mouse_moves(on: bool) -> bool {
    use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { MSG.get() } else { HWND::default() },
    };
    // SAFETY: one complete structure; the window is ours.
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// Lightweight timer callback (`T_SNAP_HOVER`): detects when the cursor dwells over any foreground
/// window's Maximize button (`HTMAXBUTTON`) for ~350 ms and shows the Windows 11-style Snap Layouts flyout.
/// Zero `SendMessageTimeoutW` overhead whenever the cursor is outside the top-right 160x56 px caption corner.
pub fn snap_hover_tick() {
    if !SHELL_MODE.get() || dragging() || PANEL_OPEN.get() >= 0 {
        if SNAP_FLY.borrow().visible {
            snap_flyout_hide();
        }
        return;
    }
    let mut pt = POINT::default();
    let known = unsafe { GetCursorPos(&mut pt) }.is_ok();
    if snap_hover_rest(known.then_some(pt)) || !known {
        return;
    }
    let lbtn = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) } < 0;
    let esc = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x1B) } < 0;

    // 1. If flyout is already visible, dismiss cleanly when Esc pressed, foreground changed, or cursor leaves bridge+flyout.
    if SNAP_FLY.borrow().visible {
        let (target, fly_rc, anchor, by_key) = {
            let st = SNAP_FLY.borrow();
            (st.target, st.fly_rc, st.anchor_pt, st.pinned_by_key)
        };
        if esc || target.0.is_null() || !unsafe { IsWindow(Some(target)) }.as_bool() {
            snap_flyout_hide();
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() && fg != target && fg != SNAP_FLY.borrow().hwnd {
            snap_flyout_hide();
            return;
        }
        let pad = s(22.0);
        let in_fly = pt.x >= fly_rc.left - pad
            && pt.x <= fly_rc.right + pad
            && pt.y >= fly_rc.top - pad
            && pt.y <= fly_rc.bottom + pad;
        let in_anchor = pt.x >= anchor.x - s(48.0)
            && pt.x <= anchor.x + s(48.0)
            && pt.y >= anchor.y - s(36.0)
            && pt.y <= fly_rc.top + s(8.0);
        if !by_key && !in_fly && !in_anchor {
            snap_flyout_hide();
        } else if by_key && lbtn && !in_fly {
            snap_flyout_hide();
        }
        return;
    }

    if lbtn {
        let mut st = SNAP_FLY.borrow_mut();
        st.dwell_since = None;
        return;
    }
    if SNAP_FLY.borrow().cooldown_until.is_some_and(|t| std::time::Instant::now() < t) {
        return;
    }

    // Fast reject: only probe HTMAXBUTTON when cursor sits inside the foreground window's top-right
    // caption band (uses DWM extended frame bounds & per-window DPI so maximized / high-DPI windows
    // never lose their top border to invisible shadow frames).
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !is_task_window(fg) || is_iconic(fg) {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }
    let mut wr = RECT::default();
    let dwm_ok = unsafe {
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            fg,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut wr as *mut RECT as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(fg, &mut wr) }.is_err() {
        return;
    }
    let win_dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(fg) };
    let ws = if win_dpi >= 96 { win_dpi as f32 / 96.0 } else { (s(96.0) as f32) / 96.0 };
    let near_caption_right = pt.x >= wr.right - (220.0 * ws).round() as i32
        && pt.x <= wr.right + (8.0 * ws).round() as i32
        && pt.y >= wr.top - (8.0 * ws).round() as i32
        && pt.y <= wr.top + (72.0 * ws).round() as i32;
    if !near_caption_right {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }

    // Query WM_NCHITTEST safely with 60ms abort-if-hung timeout so busy browsers/apps don't drop probes.
    let lp = LPARAM((((pt.y as u16 as u32) << 16) | (pt.x as u16 as u32)) as isize);
    let mut ht = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            fg,
            WM_NCHITTEST,
            WPARAM(0),
            lp,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            60,
            Some(&mut ht),
        )
    };
    if ok.0 == 0 {
        // Transient timeout while the app is busy: keep existing dwell timer rather than resetting it.
        return;
    }
    if ht != HTMAXBUTTON as usize {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }

    let now = std::time::Instant::now();
    let should_open = {
        let mut st = SNAP_FLY.borrow_mut();
        if st.dwell_hwnd != fg || st.dwell_since.is_none() {
            st.dwell_hwnd = fg;
            st.dwell_since = Some(now);
            false
        } else {
            st.dwell_since.is_some_and(|t| now.duration_since(t).as_millis() >= SNAP_FLY_DWELL_MS)
        }
    };
    if should_open {
        snap_flyout_open(fg, POINT { x: pt.x, y: wr.top + (34.0 * ws).round() as i32 }, false);
    }
}
