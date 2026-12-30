//! The lines that show where a widget will stand while it is moved.

use aether_widget_sdk::Rect as SdkRect;
use aether_widget_sdk::edit::{Guide, align};
use crate::bar::PILLS;
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::{HI, reg_class, s};
use super::board::wg_slot_to_pill;
use super::place::monitor_work_area_for;
use super::shelf_layout::PULL;
use super::stage::stage_watch;
use super::state::WG;

const WG_GUIDE_CLS: PCWSTR = w!("AetherRSWidgetGuide");

/// Does widget `id` lie over another widget? (No free space was left for it.)
pub(super) fn wg_overlaps(id: &str) -> bool {
    let ids = WG.ids.borrow();
    let pills = PILLS.borrow();
    let rect = |slot: usize| {
        let p = pills.get(wg_slot_to_pill(slot) as usize)?;
        p.want.then(|| SdkRect::new(p.x, p.y, p.x + p.w, p.y + p.ht))
    };
    let Some(me) = ids.iter().position(|s| s.as_deref() == Some(id)) else { return false };
    let Some(r) = rect(me) else { return false };
    (0..ids.len()).any(|i| i != me && ids[i].is_some() && rect(i).is_some_and(|o| o.intersects(r)))
}

unsafe extern "system" fn wg_guide_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
    if msg == WM_ERASEBKGND {
        let c = PALETTE.borrow().accent;
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let br = CreateSolidBrush(windows::Win32::Foundation::COLORREF(b(c.r) | b(c.g) << 8 | b(c.b) << 16));
        FillRect(HDC(wp.0 as *mut _), &rc, br);
        let _ = DeleteObject(br.into());
        return LRESULT(1);
    }
    stage_watch(msg, lp);
    DefWindowProcW(h, msg, wp, lp)
}

/// Show the lines a dragged widget has found. Each is a window as thin as the line, so nothing big is drawn.
pub(super) fn wg_guides(lines: &[Guide]) {
    let mut w = WG.guides.get();
    for (i, vertical) in [true, false].into_iter().enumerate() {
        let line = lines.iter().find(|g| g.vertical == vertical);
        let Some(g) = line else {
            if !w[i].0.is_null() {
                let _ = unsafe { ShowWindow(w[i], SW_HIDE) };
            }
            continue;
        };
        if w[i].0.is_null() {
            reg_class(WG_GUIDE_CLS, Some(wg_guide_proc), WNDCLASS_STYLES(0), false);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            w[i] = unsafe { CreateWindowExW(style, WG_GUIDE_CLS, PCWSTR::null(), WS_POPUP, 0, 0, 1, 1, None, None, Some(HI.get()), None) }.unwrap_or_default();
            if w[i].0.is_null() {
                continue;
            }
            let _ = unsafe { SetLayeredWindowAttributes(w[i], windows::Win32::Foundation::COLORREF(0), 215, LWA_ALPHA) };
        }
        let th = s(1.5).max(1);
        let len = (g.to - g.from).max(1);
        let (x, y, cx, cy) = if vertical { (g.at - th / 2, g.from, th, len) } else { (g.from, g.at - th / 2, len, th) };
        let _ = unsafe { SetWindowPos(w[i], Some(HWND_TOPMOST), x, y, cx, cy, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    }
    WG.guides.set(w);
}

/// Edit mode is over: the small windows go away for good, so nothing stays in memory.
pub(super) fn wg_guides_free() {
    for h in WG.guides.replace([HWND(std::ptr::null_mut()); 2]) {
        if !h.0.is_null() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}

/// Where widget `pi` (size w x h) lands when it is dragged to x, y: next to what it lines up with, else on the grid.
/// Alt = exactly where the mouse is.
pub(super) fn wg_drop_point(pi: i32, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    if unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
        wg_guides(&[]);
        return (x, y);
    }
    let others: Vec<SdkRect> = {
        let ids = WG.ids.borrow();
        let pills = PILLS.borrow();
        (0..ids.len())
            .map(wg_slot_to_pill)
            .filter(|&o| o != pi)
            .filter_map(|o| pills.get(o as usize).filter(|p| p.want).map(|p| SdkRect::new(p.x, p.y, p.x + p.w, p.y + p.ht)))
            .collect()
    };
    let (ax, ay, lines) = align(SdkRect::new(x, y, x + w, y + h), &others, monitor_work_area_for(x, y, w, h), s(PULL));
    let (gx, gy) = WG.board.borrow().snap_point(x, y);
    wg_guides(&lines);
    let has = |v: bool| lines.iter().any(|g| g.vertical == v);
    (if has(true) { ax } else { gx }, if has(false) { ay } else { gy })
}
