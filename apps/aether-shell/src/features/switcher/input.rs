//! Mouse and keys while Alt+Tab or Task View is open.

use std::time::Instant;
use windows::Win32::Graphics::Dwm::DwmUnregisterThumbnail;
use aether_shell_rt::ids::W12_KBSIG;
use aether_shell_rt::prefs::ALT_STYLE;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::s;
use crate::switcher_logic as alt;
use crate::features::task_requests::{TK_MSG, VD_MAX};
use super::accessibility::ov_acc_sel_changed;
use super::alttab::{at_reset_active, at_reset_sticky, sw_commit};
use super::alttab_draw::sw_panel_rect;
use super::cards::OvItem;
use super::draw::{ov_close_rect, ov_item_h, ov_pt_in, ov_rc, ov_rc_empty, ov_render};
use super::icons_blur::sw_blur_drop;
use super::state::{OV_SWITCH, OV_TV, TKT_FOCUS, TKT_TVREBUILD, lists, ov};
use super::taskview::{
    tv_anim_kick, tv_close, tv_desk_menu, tv_menu, tv_relayout, tv_rename_cancel, tv_rename_commit, tv_rename_start,
};
use super::thumbs::{ov_thumbs, sw_thumb_alpha, tv_bring_drag_thumb_top, tv_sync_thumbs};
use super::window::ov_close;

/// the window card at (x, y), and whether the point is on its X button.
pub(super) fn ov_hit_item(x: i32, y: i32) -> (i32, bool) {
    let items = lists().items.borrow();
    for (i, it) in items.iter().enumerate() {
        if !ov_pt_in(&it.card, x, y) {
            continue;
        }
        if ov().mode.get() == OV_SWITCH {
            let hit = sw_x_rects(it).into_iter().find(|(_, r)| ov_pt_in(r, x, y)).map(|(k, _)| k as i32);
            ov().hot_member.set(hit.unwrap_or(-1));
            return (i as i32, hit.is_some());
        }
        let xr = ov_close_rect(&it.card);
        let on_x = ov().mode.get() == OV_TV && ov_pt_in(&xr, x, y);
        return (i as i32, on_x);
    }
    ov().hot_member.set(-1);
    (-1, false)
}

static OV_HOT_M_DRAWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Alt+Tab's X button at the right end of a card's title. In a group card every member has its own X.
pub(super) fn sw_x_rects(it: &OvItem) -> Vec<(usize, RECT)> {
    let c = it.card;
    match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => {}
        alt::STYLE_ICONS => return Vec::new(), // an icon stands for the whole app
        // Which of its windows would it close? Each of them has a card of its own with an x.
        _ if it.gn > 0 => return Vec::new(),
        style => {
            let sz = s(24.0);
            let mid = if style == alt::STYLE_LIST { (c.top + c.bottom) / 2 } else { (c.top + it.thumb.top) / 2 };
            let right = c.right - s(8.0);
            return vec![(0, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))];
        }
    }
    let top = c.top + s(5.0);
    let bot = (it.thumb.top - s(3.0)).max(top + s(16.0));
    let sz = (bot - top).min(s(26.0));
    let n = (it.gn as i32).max(1);
    let seg = (c.right - c.left) / n;
    (0..n)
        .map(|k| {
            let right = c.left + seg * (k + 1) - s(4.0);
            let mid = (top + bot) / 2;
            (k as usize, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))
        })
        .collect()
}

/// Closes a window (member `k` of card `i`) from Alt+Tab without closing the panel; the other cards are arranged
/// again.
fn sw_close_member(i: i32, k: i32) {
    let Some(it) = lists().items.borrow().get(i.max(0) as usize).copied() else { return };
    let k = k.max(0) as usize;
    let h = if it.gn > 0 { it.gh[k.min(it.gn as usize - 1)] } else { it.h };
    if !crate::shell::other_windows::close(h) {
        return;
    }
    crate::features::snap::groups::snap_on_window_closed(h);
    // Release the thumbnails of the cards concerned, then remove `h` from its own card and from its snap group.
    {
        let mut items = lists().items.borrow_mut();
        let mut updated: Vec<OvItem> = Vec::with_capacity(items.len());
        for mut item in items.drain(..) {
            if item.gn > 0 {
                let members: Vec<(HWND, [f32; 4])> = (0..item.gn as usize)
                    .filter(|&m| item.gh[m] != h)
                    .map(|m| (item.gh[m], item.gf[m]))
                    .collect();
                if members.len() != item.gn as usize {
                    for t in std::iter::once(item.th).chain(item.gth.iter().copied()) {
                        if t != 0 {
                            let _ = unsafe { DwmUnregisterThumbnail(t) };
                        }
                    }
                    item.th = 0;
                    item.gth = [0; 4];
                    if members.len() >= 2 {
                        item.gh = [HWND(std::ptr::null_mut()); 4];
                        item.gf = [[0.0; 4]; 4];
                        for (idx_m, (mh, mf)) in members.iter().enumerate() {
                            item.gh[idx_m] = *mh;
                            item.gf[idx_m] = *mf;
                        }
                        item.gn = members.len() as u8;
                        item.h = item.gh[0];
                        if let Some(mm) = lists().members.borrow().iter().find(|m| m.h == item.h) {
                            item.title = mm.title;
                            item.app = mm.app;
                        }
                        updated.push(item);
                    }
                    // If group dropped to <2 members, drop the redundant group card (individual window card remains).
                } else {
                    updated.push(item);
                }
            } else if item.h == h {
                if item.th != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(item.th) };
                }
            } else {
                updated.push(item);
            }
        }
        *items = updated;
    }
    let n = lists().items.borrow().len() as i32;
    if n == 0 {
        ov_close();
        at_reset_sticky();
        at_reset_active();
        return;
    }
    if ov().sel.get() >= n {
        ov().sel.set(n - 1);
    }
    ov().hot.set(-1);
    ov().hot_member.set(-1);
    sw_relayout();
}

/// Arranges the visible Alt+Tab panel again (after a card was closed).
fn sw_relayout() {
    let ui = ov().ui.get();
    let th = ov().th.get();
    let Some(first) = lists().items.borrow().first().map(|it| it.h) else { return };
    // Release the old thumbnails; the cards move.
    {
        let mut items = lists().items.borrow_mut();
        for it in items.iter_mut() {
            for t in std::iter::once(&mut it.th).chain(it.gth.iter_mut()) {
                if *t != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                    *t = 0;
                }
            }
        }
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    ov().roll.set(None);
    ov().pos.set(ov().sel.get().max(0) as f32);
    let old = ov().rc.get();
    let rc = sw_panel_rect(m);
    ov().rc.set(rc);
    if old.right - old.left != rc.right - rc.left || old.bottom - old.top != rc.bottom - rc.top {
        // The old blur has the wrong size now; the panel uses an opaque color instead.
        sw_blur_drop();
    }
    if !th.0.is_null() {
        unsafe {
            let _ = SetWindowPos(th, Some(HWND_TOPMOST), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOACTIVATE);
        }
    }
    if ui.0.is_null() {
        return;
    }
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs();
    }
    ov_render();
    ov_thumbs();
    sw_thumb_alpha(ov().alpha.get());
}

/// the desktop card (0..=VD_MAX) at (x, y), and whether the point is on its X button.
fn ov_hit_desk(x: i32, y: i32) -> (i32, bool) {
    if ov().mode.get() != OV_TV {
        return (-1, false);
    }
    let dk = ov().desks.borrow();
    for k in 0..=(VD_MAX as usize) {
        if ov_rc_empty(&dk[k]) || !ov_pt_in(&dk[k], x, y) {
            continue;
        }
        let r = dk[k];
        let xr = ov_rc(r.right - s(28.0), r.bottom - s(28.0), r.right - s(2.0), r.bottom - s(2.0));
        let cnt = super::desktops::vd_count();
        let on_x = (k as i32) < cnt && cnt > 1 && ov_pt_in(&xr, x, y);
        return (k as i32, on_x);
    }
    (-1, false)
}

/// Asks a card's window to close and plans a new layout of Task View (350 ms).
pub(super) fn ov_post_close(h: HWND) {
    if !crate::shell::other_windows::close(h) {
        return;
    }
    unsafe {
        SetTimer(Some(TK_MSG.get()), TKT_TVREBUILD as usize, 350, None);
    }
}

/// mouse messages of the overlay's UI window; (`x`, `y`) are window coordinates.
pub(super) fn ov_mouse(m: u32, x: i32, y: i32) {
    let (hi, ix) = ov_hit_item(x, y);
    let (hd, dx) = ov_hit_desk(x, y);
    if m == WM_LBUTTONDBLCLK && ov().mode.get() == OV_TV && hd >= 0 && hd < super::desktops::vd_count() && !dx {
        tv_rename_start(hd);
        return;
    }
    if m == WM_LBUTTONDOWN {
        if ov().mode.get() == OV_TV && ov().rename_desk.get() >= 0 && hd != ov().rename_desk.get() {
            tv_rename_commit();
        }
        if ov().mode.get() == OV_TV && hi >= 0 && !ix {
            ov().drag_item.set(hi);
            ov().drag_on.set(false);
            ov().drag_from.set(POINT { x, y });
            ov().drag_at.set(POINT { x, y });
            unsafe { SetCapture(ov().ui.get()) };
        }
        return;
    }
    if m == WM_MOUSEMOVE {
        if !ov().track.get() {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: ov().ui.get(),
                dwHoverTime: 0,
            };
            ov().track.set(unsafe { TrackMouseEvent(&mut t) }.is_ok());
        }
        if ov().mode.get() == OV_TV && ov().drag_item.get() >= 0 {
            let p0 = ov().drag_from.get();
            ov().drag_at.set(POINT { x, y });
            if !ov().drag_on.get() && ((x - p0.x).abs() >= s(6.0) || (y - p0.y).abs() >= s(6.0)) {
                ov().drag_on.set(true);
                tv_bring_drag_thumb_top(ov().drag_item.get());
            }
            if ov().drag_on.get() {
                ov().desk_hot.set(hd);
                tv_sync_thumbs();
                ov_render();
                return;
            }
        }
        if hi != ov().hot.get()
            || ix != ov().hot_x.get()
            || hd != ov().desk_hot.get()
            || dx != ov().desk_hot_x.get()
            || ov().hot_member.get() != OV_HOT_M_DRAWN.get()
        {
            OV_HOT_M_DRAWN.set(ov().hot_member.get());
            ov().hot.set(hi);
            ov().hot_x.set(ix);
            ov().desk_hot.set(hd);
            ov().desk_hot_x.set(dx);
            // A reel would roll away under the pointer, so there hovering only marks the card.
            if ov().mode.get() == OV_SWITCH && hi >= 0 && hi != ov().sel.get() && !alt::scrolls(ALT_STYLE.get()) {
                ov().sel.set(hi);
                ov().glide.set(None); // hovering moves the highlight at once, without animation
                ov_acc_sel_changed();
            }
            ov_render();
        }
        return;
    }
    if m == WM_LBUTTONUP {
        if ov().mode.get() == OV_TV && ov().drag_item.get() >= 0 {
            let drag_idx = ov().drag_item.get();
            let was_drag = ov().drag_on.get();
            ov().drag_item.set(-1);
            ov().drag_on.set(false);
            let _ = unsafe { ReleaseCapture() };
            if was_drag {
                let target_h = ov_item_h(drag_idx);
                if hd >= 0 && !target_h.0.is_null() && hd != super::desktops::vd_current() {
                    // Move window to target desktop (or auto-create when dropped on + New desktop)
                    // while preserving its exact rect, monitor, DPI, and maximized/normal state.
                    super::desktops::vd_move(target_h, hd);
                    let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
                    tv_relayout();
                } else {
                    tv_sync_thumbs();
                    ov_render();
                }
                return;
            }
        }
        if ov().mode.get() == OV_SWITCH {
            if hi >= 0 && ix {
                sw_close_member(hi, ov().hot_member.get());
                return;
            }
            if hi >= 0 {
                ov().sel.set(hi);
                at_reset_active();
                sw_commit(0);
            }
            return;
        }
        if hi >= 0 && ix {
            ov_post_close(ov_item_h(hi));
            return;
        }
        if hi >= 0 {
            tv_close(Some(ov_item_h(hi)));
            return;
        }
        if hd >= 0 && dx {
            super::desktops::vd_close(hd);
            tv_relayout();
            return;
        }
        if hd >= 0 && hd == super::desktops::vd_count() {
            super::desktops::vd_new(false);
            tv_relayout();
            return;
        }
        if hd >= 0 {
            let old_d = super::desktops::vd_current();
            if hd != old_d {
                super::desktops::vd_go(hd, false);
                if aether_core::anim::is_enabled() {
                    ov().slide_dir.set(if hd > old_d { 1 } else { -1 });
                    ov().slide_t0.set(Some(Instant::now()));
                }
                tv_relayout();
                if aether_core::anim::is_enabled() {
                    tv_anim_kick();
                }
            }
            return;
        }
        tv_close(None);
        return;
    }
    if m == WM_MBUTTONUP && ov().mode.get() == OV_TV && hi >= 0 {
        ov_post_close(ov_item_h(hi));
        return;
    }
    if m == WM_RBUTTONUP && ov().mode.get() == OV_TV {
        let rc = ov().rc.get();
        let pt = POINT { x: x + rc.left, y: y + rc.top };
        if hi >= 0 {
            tv_menu(hi, pt);
        } else if hd >= 0 && hd < super::desktops::vd_count() {
            tv_desk_menu(hd, pt);
        }
    }
}

/// keys in Task View's UI window (Esc, arrows, Tab, Enter, Space, Delete, F2 inline rename).
pub(super) fn tv_key(vk: u16) {
    if ov().mode.get() != OV_TV {
        return;
    }
    if ov().rename_desk.get() >= 0 {
        if vk == VK_RETURN.0 {
            tv_rename_commit();
        } else if vk == VK_ESCAPE.0 {
            tv_rename_cancel();
        } else {
            let mut buf = lists().rename_text.borrow_mut();
            if crate::text_edit::key("tv-rename", &mut buf, vk, 48) {
                drop(buf);
                ov_render();
            }
        }
        return;
    }
    if vk == VK_F2.0 {
        tv_rename_start(super::desktops::vd_current());
        return;
    }
    if vk == VK_ESCAPE.0 {
        if ov().drag_on.get() || ov().drag_item.get() >= 0 {
            ov().drag_item.set(-1);
            ov().drag_on.set(false);
            let _ = unsafe { ReleaseCapture() };
            tv_sync_thumbs();
            ov_render();
            return;
        }
        tv_close(None);
        return;
    }
    let n = lists().items.borrow().len() as i32;
    if n == 0 {
        return;
    }
    let sel = ov().sel.get();
    if vk == VK_RIGHT.0 || vk == VK_DOWN.0 || vk == VK_TAB.0 {
        ov().sel.set((sel + 1) % n);
        ov_render();
    } else if vk == VK_LEFT.0 || vk == VK_UP.0 {
        ov().sel.set((sel - 1 + n) % n);
        ov_render();
    } else if (vk == VK_RETURN.0 || vk == VK_SPACE.0) && sel >= 0 {
        tv_close(Some(ov_item_h(sel)));
    } else if vk == VK_DELETE.0 && sel >= 0 {
        ov_post_close(ov_item_h(sel));
    }
}

/// A key press for `SendInput`.
pub(super) fn ov_key_input(vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: W12_KBSIG,
            },
        },
    }
}
