//! The layouts that open over a window's maximize button.

use std::mem::size_of;
use aether_core::uia::{Item, Role};
use aether_shell_rt::bar::{PANEL_OPEN, layer_present};
use aether_shell_rt::drawing::{BR, MEMDC, RT, TF_XSC, ensure_mem, fill_rr, rf, rgba, set_color, text};
use aether_shell_rt::ids::WM_W12_RENDER;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{HI, MSG, kill_timer, s, sf};
use aether_shell_rt::window_identity::is_task_window;

// The prelude doesn't export Dwm.
use super::slots::{hit_test, in_area, is_iconic, takes_area};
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
    /// The window in front when it opened: over a window that isn't in front it stays open too.
    front: HWND,
    work_rc: RECT,
    fly_rc: RECT,
    anchor_pt: POINT,
    pinned_by_key: bool,
    hover: Option<(usize, usize)>,
    /// Opened with the keyboard: the layout chosen with a number, so that the next number is a place in it.
    numbered: Option<usize>,
    /// The area the window is in now.
    now: Option<[f32; 4]>,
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
    front: HWND(std::ptr::null_mut()),
    work_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    fly_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    anchor_pt: POINT { x: 0, y: 0 },
    pinned_by_key: false,
    hover: None,
    numbered: None,
    now: None,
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
    let (numbers, numbered, now) = {
        let st = SNAP_FLY.borrow();
        (st.pinned_by_key, st.numbered, st.now)
    };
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
            let here = now.is_some_and(|n| n.iter().zip(&def.zones[zi].1).all(|(a, b)| (a - b).abs() < 0.02));
            let fill = if is_hot { pal.accent } else { zone_idle };
            fill_rr(zr.left, zr.top, zr.right, zr.bottom, sf(4.0), fill, if is_hot { 0.95 } else { 1.0 });
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(if is_hot { rgba(255, 255, 255, 0.65) } else if here { pal.accent } else { zone_edge }, 1.0);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(zr.left + 0.5, zr.top + 0.5, zr.right - 0.5, zr.bottom - 0.5),
                    radiusX: sf(4.0),
                    radiusY: sf(4.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, if here && !is_hot { sf(1.5) } else { 1.0 }, None) };
            }
            if numbered == Some(li) {
                let ink = if is_hot { rgba(255, 255, 255, 1.0) } else { pal.text };
                text(&(zi + 1).to_string(), TF_XSC.borrow().as_ref(), zr.left, zr.top, zr.right, zr.bottom, ink, 1.0);
            }
        }
        if numbers && numbered.is_none() {
            let (x, y, d) = (cr.right - sf(17.0), cr.bottom - sf(17.0), sf(15.0));
            fill_rr(x, y, x + d, y + d, sf(4.0), bg, 1.0);
            text(&(li + 1).to_string(), TF_XSC.borrow().as_ref(), x, y, x + d, y + d, pal.text, 1.0);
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
    aether_shell_rt::win::tell(h, snap_fly_places);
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
    if !hwnd.0.is_null() {
        // SAFETY: our own window; the mark says that it is drawn through WM_W12_RENDER.
        let _ = unsafe { SetPropW(hwnd, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void))) };
    }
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
    let now = in_area(target);
    {
        let mut st = SNAP_FLY.borrow_mut();
        st.visible = true;
        st.target = target;
        // SAFETY: a plain question.
        st.front = unsafe { GetForegroundWindow() };
        st.work_rc = work;
        st.fly_rc = fly_rc;
        st.anchor_pt = anchor;
        st.pinned_by_key = by_key;
        st.hover = None;
        st.numbered = None;
        st.now = now;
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
    if by_key {
        // SAFETY: our own window, asked for by a key.
        let _ = unsafe { SetForegroundWindow(h) };
        snap_fly_choose(h, Some((0, 0)));
    }
}

/// The zone under the mouse or chosen with the keyboard: it is lit, and its place on the screen is shown.
fn snap_fly_choose(h: HWND, new: Option<(usize, usize)>) {
    let (changed, fly_rc, work, target) = {
        let mut st = SNAP_FLY.borrow_mut();
        let changed = st.hover != new;
        st.hover = new;
        (changed, st.fly_rc, st.work_rc, st.target)
    };
    if !changed {
        return;
    }
    snap_fly_paint(h, fly_rc, new);
    let prev = preview_window();
    if prev.0.is_null() {
        return;
    }
    let Some((li, zi)) = new else {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(prev, SW_HIDE) };
        return;
    };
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
    // SAFETY: our own windows; a target that is gone gives an error.
    unsafe {
        let _ = ShowWindow(prev, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(prev, Some(target), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Puts the window into the zone.
fn snap_fly_pick(picked: Option<(usize, usize)>) {
    let (target, work) = {
        let mut st = SNAP_FLY.borrow_mut();
        st.cooldown_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(700));
        (st.target, st.work_rc)
    };
    snap_flyout_hide();
    if let Some((li, zi)) = picked {
        crate::shell::other_windows::activate_window(target);
        super::assist::settle(target, work, DRAG_LAYOUTS[li].zones, zi);
    }
}

/// Closes it without a choice. The window it was opened for gets the keyboard back.
fn snap_fly_leave() {
    let (h, target) = {
        let st = SNAP_FLY.borrow();
        (st.hwnd, st.target)
    };
    // SAFETY: a plain question.
    let had_keys = unsafe { GetForegroundWindow() } == h;
    snap_flyout_hide();
    if had_keys {
        crate::shell::other_windows::activate_window(target);
    }
}

/// The zone an arrow key goes to: the nearest one on that side.
fn snap_fly_beside(from: (usize, usize), key: VIRTUAL_KEY) -> Option<(usize, usize)> {
    let mid = |r: D2D_RECT_F| ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
    let (x, y) = mid(snap_fly_zone_rect(from.0, from.1));
    let zones = DRAG_LAYOUTS.iter().enumerate().flat_map(|(li, d)| (0..d.zones.len()).map(move |zi| (li, zi)));
    let far = |z: (usize, usize)| {
        let (zx, zy) = mid(snap_fly_zone_rect(z.0, z.1));
        let (ahead, aside) = match key {
            VK_LEFT => (x - zx, zy - y),
            VK_RIGHT => (zx - x, zy - y),
            VK_UP => (y - zy, zx - x),
            _ => (zy - y, zx - x),
        };
        (ahead > 1.0).then_some((z, ahead + aside.abs() * 2.0))
    };
    zones.filter_map(far).min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// Win+Z gives the keyboard to the flyout: arrows, Tab, Enter, and Esc.
fn snap_fly_key(h: HWND, key: VIRTUAL_KEY) {
    let now = SNAP_FLY.borrow().hover;
    let number = [VK_1.0, VK_NUMPAD1.0].into_iter().find(|n| (*n..n + 9).contains(&key.0)).map(|n| usize::from(key.0 - n));
    if let Some(n) = number {
        // First a layout, then a place in it.
        let layout = SNAP_FLY.borrow().numbered;
        match layout {
            None if n < DRAG_LAYOUTS.len() => {
                SNAP_FLY.borrow_mut().numbered = Some(n);
                snap_fly_choose(h, None);
                snap_fly_choose(h, Some((n, 0)));
            }
            Some(li) if n < DRAG_LAYOUTS[li].zones.len() => snap_fly_pick(Some((li, n))),
            _ => {}
        }
        return;
    }
    if key != VK_RETURN {
        SNAP_FLY.borrow_mut().numbered = None;
    }
    match (key, now) {
        (VK_ESCAPE, _) => snap_fly_leave(),
        (VK_RETURN | VK_SPACE, Some(_)) => snap_fly_pick(now),
        (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, Some(z)) => {
            if let Some(to) = snap_fly_beside(z, key) {
                snap_fly_choose(h, Some(to));
            }
        }
        (VK_TAB, Some(z)) => {
            let all: Vec<_> = DRAG_LAYOUTS.iter().enumerate().flat_map(|(li, d)| (0..d.zones.len()).map(move |zi| (li, zi))).collect();
            // SAFETY: a plain question about the keyboard.
            let back = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
            let i = all.iter().position(|a| *a == z).unwrap_or(0) + if back { all.len() - 1 } else { 1 };
            snap_fly_choose(h, Some(all[i % all.len()]));
        }
        (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB, None) => snap_fly_choose(h, Some((0, 0))),
        _ => {}
    }
}

/// The zones, for a screen reader.
fn snap_fly_places() -> Vec<Item> {
    let hover = SNAP_FLY.borrow().hover;
    let mut out = Vec::new();
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        for (zi, zone) in def.zones.iter().enumerate() {
            let r = snap_fly_zone_rect(li, zi);
            let at = [r.left, r.top, r.right, r.bottom];
            let mut item = Item::new((li * 10 + zi) as i32 + 1, Role::Button, at).called(zone.0);
            item.name = format!("{}, {}", item.name, crate::lang::tr(def.name));
            out.push(Item { focused: hover == Some((li, zi)), ..item });
        }
    }
    out
}

unsafe extern "system" fn snap_fly_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_W12_RENDER => {
            let _ = RemovePropW(h, w!("w12p"));
            let (seen, fly_rc, hover) = {
                let st = SNAP_FLY.borrow();
                (st.visible, st.fly_rc, st.hover)
            };
            if seen {
                snap_fly_paint(h, fly_rc, hover);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            snap_fly_key(h, VIRTUAL_KEY(wp.0 as u16));
            return LRESULT(0);
        }
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
            if SNAP_FLY.borrow().visible {
                snap_flyout_hide();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            snap_fly_choose(h, snap_fly_hit_local(lx, ly));
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            if msg == WM_LBUTTONUP {
                snap_fly_pick(snap_fly_hit_local(lx, ly));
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

/// Lightweight timer callback (`T_SNAP_HOVER`): detects when the cursor dwells over any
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
        if esc {
            return snap_fly_leave();
        }
        if target.0.is_null() || !unsafe { IsWindow(Some(target)) }.as_bool() {
            snap_flyout_hide();
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        let (own, front) = {
            let st = SNAP_FLY.borrow();
            (st.hwnd, st.front)
        };
        if !fg.0.is_null() && ![target, own, front].contains(&fg) {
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

    // Two windows side by side are both in view, so it is the window under the mouse that counts, not the one in front.
    // Fast reject: only probe HTMAXBUTTON when cursor sits inside that window's top-right
    // caption band (uses DWM extended frame bounds & per-window DPI so maximized / high-DPI windows
    // never lose their top border to invisible shadow frames).
    // SAFETY: plain questions; no window gives null.
    let fg = unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) };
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
    // Transient timeout while the app is busy: keep existing dwell timer rather than resetting it.
    let Some(ht) = hit_test(fg, pt) else { return };
    if ht != HTMAXBUTTON {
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
    if should_open && takes_area(fg) {
        snap_flyout_open(fg, POINT { x: pt.x, y: wr.top + (34.0 * ws).round() as i32 }, false);
    }
}
