//! The live pictures on the cards. Windows (DWM) draws them; here is only where, and how visible.

use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;
use aether_shell_rt::win::{s, sf};
use crate::features::task_requests::VD_MAX;
use super::alttab_draw::{sw_member_rect, sw_present_rc, sw_view_rect};
use super::cards::OvItem;
use super::draw::ov_rc;
use super::state::{OV_SWITCH, OV_TV, lists, ov};
use super::taskview::tv_anim_params;

/// releases every window and desktop thumbnail.
pub(super) fn ov_unthumb() {
    {
        let mut items = lists().items.borrow_mut();
        for it in items.iter_mut() {
            if it.th != 0 {
                let _ = unsafe { DwmUnregisterThumbnail(it.th) };
                it.th = 0;
            }
            for t in it.gth.iter_mut() {
                if *t != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                    *t = 0;
                }
            }
        }
    }
    let mut dk = ov().desk_thumbs.borrow_mut();
    for t in dk.iter_mut() {
        if *t != 0 {
            let _ = unsafe { DwmUnregisterThumbnail(*t) };
            *t = 0;
        }
    }
}

/// places a DWM thumbnail with an opacity (for Task View's transitions).
pub(super) fn ov_thumb_props_alpha(th: isize, mut dst: RECT, src: Option<&RECT>, fit: bool, visible: bool, opacity: u8) {
    if fit {
        if let Ok(sz) = unsafe { DwmQueryThumbnailSourceSize(th) } {
            if sz.cx > 0 && sz.cy > 0 {
                let bw = (dst.right - dst.left) as f32;
                let bh = (dst.bottom - dst.top) as f32;
                let sx = sz.cx as f32;
                let sy = sz.cy as f32;
                let k = if bw / sx < bh / sy { bw / sx } else { bh / sy };
                let w = sx * k;
                let h = sy * k;
                dst.left += ((bw - w) / 2.0) as i32;
                dst.top += ((bh - h) / 2.0) as i32;
                dst.right = dst.left + w as i32;
                dst.bottom = dst.top + h as i32;
            }
        }
    }
    let mut p = DWM_THUMBNAIL_PROPERTIES::default();
    let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY;
    if src.is_some() {
        flags |= DWM_TNP_RECTSOURCE;
    }
    p.dwFlags = flags;
    p.rcDestination = dst;
    if let Some(s) = src {
        p.rcSource = *s;
    }
    p.fVisible = BOOL::from(visible && opacity > 0);
    p.opacity = opacity;
    p.fSourceClientAreaOnly = BOOL(0);
    let _ = unsafe { DwmUpdateThumbnailProperties(th, &p) };
}

/// places a DWM thumbnail. `fit` = letterbox (keeps the source's proportions).
fn ov_thumb_props(th: isize, dst: RECT, src: Option<&RECT>, fit: bool, visible: bool) {
    ov_thumb_props_alpha(th, dst, src, fit, visible, 255);
}

/// Best desktop HWND for Task View wallpaper & virtual desktop preview thumbnails:
/// uses Wallpaper Engine's live `WorkerW` container when active, otherwise AetherRS `DESK`.
pub(super) fn tv_desktop_source() -> HWND {
    if let Some(live_we) = crate::features::wallpaper::stack::primary_live_container() {
        return live_we;
    }
    DESK.get()
}

/// Transform a Task View rect around monitor center `(cx, cy)` using scale + offsets.
pub(super) fn tv_xform_rect(r: RECT, cx: f32, cy: f32, scale: f32, dx: f32, dy: f32) -> RECT {
    let map_x = |x: i32| (cx + (x as f32 - cx) * scale + dx).round() as i32;
    let map_y = |y: i32| (cy + (y as f32 - cy) * scale + dy).round() as i32;
    RECT {
        left: map_x(r.left),
        top: map_y(r.top),
        right: map_x(r.right),
        bottom: map_y(r.bottom),
    }
}

/// Compute the floating miniature `(card_rect, thumb_rect)` following the pointer 1:1 while
/// dragging a Task View window card toward a Virtual Desktop.
pub(super) fn tv_drag_rects(it: &OvItem, cur: POINT) -> (RECT, RECT) {
    let orig_w = (it.card.right - it.card.left).max(1) as f32;
    let orig_h = (it.card.bottom - it.card.top).max(1) as f32;
    let asp = (orig_w / orig_h).clamp(0.85, 2.2);
    let w = (orig_w * 0.56).clamp(sf(168.0), sf(256.0));
    let h = (w / asp).clamp(sf(108.0), sf(172.0));
    let l = (cur.x as f32 - w * 0.5).round() as i32;
    let t = (cur.y as f32 - h * 0.5).round() as i32;
    let r = l + w.round() as i32;
    let b = t + h.round() as i32;
    let pad = s(6.0);
    let hdr = s(26.0);
    let card = ov_rc(l, t, r, b);
    let thumb = ov_rc(l + pad, t + hdr, (r - pad).max(l + pad + 1), (b - pad).max(t + hdr + 1));
    (card, thumb)
}

/// Re-register the dragged window's DWM thumbnail last on `Overlay::th` so DWM composites it above all
/// other window and desktop thumbnails during live dragging.
pub(super) fn tv_bring_drag_thumb_top(idx: i32) {
    if idx < 0 {
        return;
    }
    let th_hwnd = ov().th.get();
    if th_hwnd.0.is_null() {
        return;
    }
    let mut items = lists().items.borrow_mut();
    let Some(it) = items.get_mut(idx as usize) else { return };
    if it.h.0.is_null() || it.th == 0 {
        return;
    }
    let _ = unsafe { DwmUnregisterThumbnail(it.th) };
    it.th = 0;
    if let Ok(v) = unsafe { DwmRegisterThumbnail(th_hwnd, it.h) } {
        it.th = v;
    }
}

/// Update all Task View DWM thumbnail rects & opacities to match the current animation frame.
pub(super) fn tv_sync_thumbs() {
    if ov().mode.get() != OV_TV {
        return;
    }
    let rc = ov().rc.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (cx, cy) = (wi as f32 * 0.5, hi as f32 * 0.5);
    let (bg_p, strip_dy, _, _, _, _) = tv_anim_params(0);
    let bg_alpha = (bg_p * 255.0).round().clamp(0.0, 255.0) as u8;

    let desk_src = tv_desktop_source();
    let mut ds = RECT::default();
    if !desk_src.0.is_null() {
        let _ = unsafe { GetWindowRect(desk_src, &mut ds) };
    }
    let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);

    let bg_th = ov().bg_thumb.get();
    if bg_th != 0 {
        let dst = ov_rc(0, 0, wi, hi);
        ov_thumb_props_alpha(bg_th, dst, Some(&src), false, true, bg_alpha);
    }

    let lim = super::desktops::vd_count().min(VD_MAX).max(0) as usize;
    let strip_sc = 0.96 + 0.04 * bg_p;
    for k in 0..lim {
        let th_k = ov().desk_thumbs.borrow()[k];
        if th_k == 0 {
            continue;
        }
        let mut d = ov().desks.borrow()[k];
        d.left += s(6.0);
        d.top += s(6.0);
        d.right -= s(6.0);
        d.bottom -= s(30.0);
        let ad = tv_xform_rect(d, cx, d.top as f32, strip_sc, 0.0, strip_dy);
        ov_thumb_props_alpha(th_k, ad, Some(&src), false, true, bg_alpha);
    }

    let dragging = ov().drag_on.get();
    let drag_idx = ov().drag_item.get();
    let drag_cur = ov().drag_at.get();
    let items = lists().items.borrow();
    for (i, it) in items.iter().enumerate() {
        if it.th == 0 {
            continue;
        }
        if dragging && i as i32 == drag_idx {
            let (_fc, ft) = tv_drag_rects(it, drag_cur);
            ov_thumb_props_alpha(it.th, ft, None, true, true, 236);
            continue;
        }
        let (_, _, sc, dy, dx, af) = tv_anim_params(i);
        let mul = if dragging { 0.88 } else { 1.0 };
        let a = (af * mul * 255.0).round().clamp(0.0, 255.0) as u8;
        let td = tv_xform_rect(it.thumb, cx, cy, sc, dx, dy);
        ov_thumb_props_alpha(it.th, td, None, true, true, a);
    }
}

/// registers and places the window thumbnails; in Task View the desktop thumbnails too.
pub(super) fn ov_thumbs() {
    let th = ov().th.get();
    if th.0.is_null() {
        return;
    }
    let n = lists().items.borrow().len();
    for i in 0..n {
        let (h, thumb, mut th_i, grp) = {
            let items = lists().items.borrow();
            let it = &items[i];
            (it.h, it.thumb, it.th, if it.gn > 0 { Some(*it) } else { None })
        };
        // Icon and list styles have no preview area; cards rolled out of the panel need no live preview.
        let hidden = ov().mode.get() == OV_SWITCH
            && (thumb.right <= thumb.left || thumb.bottom <= 0 || thumb.right <= 0 || {
                let rc = ov().rc.get();
                thumb.top >= rc.bottom - rc.top || thumb.left >= rc.right - rc.left
            });
        // A snap group's card: one thumbnail per member, where it is snapped.
        if let Some(it) = grp {
            lists().items.borrow_mut()[i].live = !hidden;
            for k in 0..it.gn as usize {
                let mut t = if k == 0 { it.th } else { it.gth[k] };
                if hidden {
                    if t != 0 {
                        ov_thumb_props(t, thumb, None, false, false);
                    }
                    continue;
                }
                if t == 0 {
                    match unsafe { DwmRegisterThumbnail(th, it.gh[k]) } {
                        Ok(v) => t = v,
                        Err(_) => continue,
                    }
                    let mut items = lists().items.borrow_mut();
                    if k == 0 {
                        items[i].th = t;
                    } else {
                        items[i].gth[k] = t;
                    }
                }
                let a = ((ov().alpha.get() as f32 * it.dim) as u8).max(1);
                ov_thumb_props_alpha(t, sw_view_rect(sw_member_rect(&it, k)), None, true, true, a);
            }
            continue;
        }
        // Task View: a minimized window keeps its large icon (drawn by ov_render). Alt+Tab: it gets a DWM thumbnail,
        // like in Windows (which can be empty when the program keeps no picture).
        if ov().mode.get() != OV_SWITCH && unsafe { IsIconic(h) }.as_bool() {
            continue;
        }
        if hidden {
            if th_i != 0 {
                ov_thumb_props(th_i, thumb, None, false, false);
            }
            lists().items.borrow_mut()[i].live = false;
            continue;
        }
        if th_i == 0 {
            match unsafe { DwmRegisterThumbnail(th, h) } {
                Ok(v) => th_i = v,
                Err(_) => {
                    lists().items.borrow_mut()[i].th = 0;
                    continue;
                }
            }
            lists().items.borrow_mut()[i].th = th_i;
        }
        if ov().mode.get() == OV_SWITCH {
            let dim = lists().items.borrow()[i].dim;
            // Never 0: that hides the preview, and the fade (`sw_thumb_alpha`) only changes the opacity afterwards.
            let a = ((ov().alpha.get() as f32 * dim) as u8).max(1);
            ov_thumb_props_alpha(th_i, sw_view_rect(thumb), None, true, true, a);
            lists().items.borrow_mut()[i].live = a > 0;
        } else {
            ov_thumb_props(th_i, thumb, None, true, true);
        }
    }
    if ov().mode.get() != OV_TV {
        return;
    }
    let desk = tv_desktop_source();
    let bg = ov().bg.get();
    if desk.0.is_null() || bg.0.is_null() {
        return;
    }
    let mut ds = RECT::default();
    let _ = unsafe { GetWindowRect(desk, &mut ds) };
    let rc = ov().rc.get();
    let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);
    let lim = super::desktops::vd_count().min(VD_MAX).max(0) as usize;
    for k in 0..lim {
        let mut th_k = ov().desk_thumbs.borrow()[k];
        if th_k == 0 {
            // Register per-desktop live wallpaper preview on Overlay::bg so Overlay::ui can paint crisp
            // scaled mini-window previews + app icons cleanly ON TOP of each desktop wallpaper!
            match unsafe { DwmRegisterThumbnail(bg, desk) } {
                Ok(v) => th_k = v,
                Err(_) => {
                    ov().desk_thumbs.borrow_mut()[k] = 0;
                    continue;
                }
            }
            ov().desk_thumbs.borrow_mut()[k] = th_k;
        }
        let mut d = ov().desks.borrow()[k];
        d.left += s(6.0);
        d.top += s(6.0);
        d.right -= s(6.0);
        d.bottom -= s(30.0);
        ov_thumb_props(th_k, d, Some(&src), false, true);
    }
    tv_sync_thumbs();
}

/// The alpha of the Alt+Tab thumbnails (0–255), which follows the panel's fade. Only cards with a thumbnail.
pub(super) fn sw_thumb_alpha(a: u8) {
    for it in lists().items.borrow().iter() {
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity: (a as f32 * it.dim) as u8,
            ..Default::default()
        };
        for t in std::iter::once(it.th).chain(it.gth.iter().copied()) {
            if t != 0 {
                let _ = unsafe { DwmUpdateThumbnailProperties(t, &p) };
            }
        }
    }
}

/// The previews live in their own window, which moves together with the panel.
pub(super) fn sw_thumbs_follow() {
    let rc = sw_present_rc();
    let th = ov().th.get();
    if !th.0.is_null() {
        let _ = unsafe { SetWindowPos(th, None, rc.left, rc.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}
