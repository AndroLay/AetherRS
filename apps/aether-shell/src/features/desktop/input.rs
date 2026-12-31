//! The messages of the desktop window that belong to the icons: mouse, keyboard, menu key, timers.

use std::mem::size_of;
use aether_shell_rt::prelude::*;
use super::commands::{desk_background_menu, item_menu, menu_msg, open_icon, paste, verb_on_selection};
use super::drag::start_drag;
use super::draw::{WM_DESK_LAYER, draw_layer, invalidate_all, invalidate_icon, invalidate_rect, norm_rect};
use super::icons::{
    T_DESK_RELOAD, WM_DESK_NOTIFY, desk_icons_reload, desk_icons_update, on_notify, rows_per_column, schedule_reload,
    work_area,
};
use super::rename::{WM_DESK_RENAME_END, begin_rename, end_rename};
use super::selection::{apply_selection, clear_selection, hit, select_only, selected_indices, set_focus_anchor};
use super::state::{Marquee, Press, desk_hwnd, state, state_mut};

fn lparam_pt(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 }
}

fn to_screen(p: POINT) -> POINT {
    let mut s = p;
    let _ = unsafe { ClientToScreen(desk_hwnd(), &mut s) };
    s
}

fn icon_center(i: usize) -> POINT {
    let st = state();
    match (st.m, st.icons.get(i)) {
        (Some(m), Some(ic)) => POINT { x: ic.x + m.cell_w / 2, y: ic.y + m.cell_h / 2 },
        _ => POINT { x: 0, y: 0 },
    }
}

fn on_lbutton_down(p: POINT, mods: u32) {
    let h = desk_hwnd();
    if state().rename.is_some() {
        end_rename(true);
    }
    // SAFETY: our own window.
    unsafe {
        let _ = SetFocus(Some(h));
    }
    let ctrl = mods & 0x8 != 0;
    let shift = mods & 0x4 != 0;
    if let Some(i) = hit(p.x, p.y) {
        if ctrl {
            apply_selection(|k, s| if k == i { !s } else { s });
            set_focus_anchor(i as i32, true);
        } else if shift {
            let a = state().anchor;
            let a = if a < 0 { i } else { a as usize };
            let (lo, hi) = (a.min(i), a.max(i));
            apply_selection(|k, _| k >= lo && k <= hi);
            set_focus_anchor(i as i32, false);
        } else if !state().icons[i].selected {
            select_only(i);
        } else {
            set_focus_anchor(i as i32, true);
        }
        state_mut().press = Some(Press { pt: p, idx: i, mods });
    } else {
        if !ctrl {
            clear_selection();
        }
        let base: Vec<bool> = state().icons.iter().map(|i| i.selected).collect();
        state_mut().marquee = Some(Marquee { start: p, cur: p, base });
    }
    unsafe { SetCapture(h) };
}

fn on_mouse_move(p: POINT, mods: u32) {
    let h = desk_hwnd();
    // Drag threshold of an icon.
    let drag = {
        let st = state();
        st.press.as_ref().map(|pr| {
            let cx = unsafe { GetSystemMetrics(SM_CXDRAG) };
            let cy = unsafe { GetSystemMetrics(SM_CYDRAG) };
            (p.x - pr.pt.x).abs() > cx || (p.y - pr.pt.y).abs() > cy
        })
    };
    if let Some(moved) = drag {
        if moved {
            let start_pt = state_mut().press.take().map_or(p, |pr| pr.pt);
            let _ = unsafe { ReleaseCapture() };
            start_drag(start_pt);
        }
        return;
    }
    let mq = {
        let mut st = state_mut();
        st.marquee.as_mut().map(|mq| {
            let old = norm_rect(mq.start, mq.cur);
            mq.cur = p;
            (old, norm_rect(mq.start, mq.cur), mq.base.clone())
        })
    };
    if let Some((old, new, base)) = mq {
        let ctrl = mods & 0x8 != 0;
        let cells: Vec<RECT> = {
            let st = state();
            let m = st.m;
            st.icons
                .iter()
                .map(|ic| match m {
                    Some(m) => RECT { left: ic.x + 2, top: ic.y + 2, right: ic.x + m.cell_w - 2, bottom: ic.y + m.cell_h },
                    None => RECT::default(),
                })
                .collect()
        };
        let inter = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        apply_selection(|k, _| {
            let hitk = inter(&cells[k], &new);
            let b = base.get(k).copied().unwrap_or(false);
            if ctrl { b ^ hitk } else { b || hitk }
        });
        let u = RECT {
            left: old.left.min(new.left) - 1,
            top: old.top.min(new.top) - 1,
            right: old.right.max(new.right) + 1,
            bottom: old.bottom.max(new.bottom) + 1,
        };
        invalidate_rect(&u);
        return;
    }
    let new = hit(p.x, p.y).map_or(-1, |i| i as i32);
    let (old, track) = {
        let mut st = state_mut();
        let old = std::mem::replace(&mut st.hover, new);
        let track = !st.tracking_leave;
        st.tracking_leave = true;
        (old, track)
    };
    if old != new {
        invalidate_icon(old);
        invalidate_icon(new);
    }
    if track {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut tme) };
    }
}

fn on_lbutton_up() {
    let (press, mq) = {
        let mut st = state_mut();
        (st.press.take(), st.marquee.take())
    };
    if let Some(pr) = press {
        if pr.mods & (0x8 | 0x4) == 0 {
            select_only(pr.idx);
        }
    }
    if let Some(mq) = mq {
        let r = norm_rect(mq.start, mq.cur);
        invalidate_rect(&RECT { left: r.left - 1, top: r.top - 1, right: r.right + 1, bottom: r.bottom + 1 });
    }
    let _ = unsafe { ReleaseCapture() };
}

fn move_focus(dx: i32, dy: i32) {
    let n = state().icons.len() as i32;
    if n == 0 {
        return;
    }
    let rows = rows_per_column();
    let f = state().focus;
    let next = if f < 0 { 0 } else { (f + dy + dx * rows).clamp(0, n - 1) };
    select_only(next as usize);
}

fn on_key(vk: u32) -> bool {
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    match vk {
        v if v == VK_F5.0 as u32 => desk_icons_reload(),
        v if v == VK_F2.0 as u32 => {
            let f = state().focus;
            let sel = selected_indices();
            let i = if f >= 0 && sel.contains(&(f as usize)) { Some(f as usize) } else { sel.first().copied() };
            if let Some(i) = i {
                begin_rename(i);
            }
        }
        v if v == VK_RETURN.0 as u32 => {
            for i in selected_indices().into_iter().take(15) {
                open_icon(i);
            }
        }
        v if v == VK_DELETE.0 as u32 => verb_on_selection("delete"),
        v if v == VK_UP.0 as u32 => move_focus(0, -1),
        v if v == VK_DOWN.0 as u32 => move_focus(0, 1),
        v if v == VK_LEFT.0 as u32 => move_focus(-1, 0),
        v if v == VK_RIGHT.0 as u32 => move_focus(1, 0),
        0x41 if ctrl => apply_selection(|_, _| true),
        0x43 if ctrl => verb_on_selection("copy"),
        0x58 if ctrl => verb_on_selection("cut"),
        0x56 if ctrl => paste("paste"),
        _ => return false,
    }
    true
}

/// The desktop window's messages this module handles (mouse, keyboard, menu, rename, changes). `None` = pass on to
/// desk_proc/DefWindowProc.
pub fn desk_icons_on_message(_h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if aether_shell_core::links::foreign_menu::on_message(m, wp) {
        return Some(LRESULT(0));
    }
    if let Some(r) = menu_msg(m, wp, lp) {
        return Some(r);
    }
    match m {
        WM_LBUTTONDOWN => on_lbutton_down(lparam_pt(lp), wp.0 as u32),
        WM_MOUSEMOVE => on_mouse_move(lparam_pt(lp), wp.0 as u32),
        WM_LBUTTONUP => on_lbutton_up(),
        WM_CAPTURECHANGED => {
            let mq = {
                let mut st = state_mut();
                st.press = None;
                st.marquee.take()
            };
            if mq.is_some() {
                invalidate_all();
            }
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            let old = {
                let mut st = state_mut();
                st.tracking_leave = false;
                std::mem::replace(&mut st.hover, -1)
            };
            invalidate_icon(old);
        }
        WM_LBUTTONDBLCLK => {
            let p = lparam_pt(lp);
            if let Some(i) = hit(p.x, p.y) {
                select_only(i);
                open_icon(i);
            }
        }
        WM_RBUTTONDOWN => {
            let p = lparam_pt(lp);
            let _ = unsafe { SetFocus(Some(desk_hwnd())) };
            if let Some(i) = hit(p.x, p.y) {
                if !state().icons[i].selected {
                    select_only(i);
                }
            }
        }
        WM_RBUTTONUP => {
            let p = lparam_pt(lp);
            let shift = wp.0 as u32 & 0x4 != 0;
            if let Some(i) = hit(p.x, p.y) {
                if !state().icons[i].selected {
                    select_only(i);
                }
                item_menu(to_screen(p), shift);
            } else {
                clear_selection();
                desk_background_menu(to_screen(p));
            }
        }
        WM_CONTEXTMENU => {
            // Only from the keyboard (menu key / Shift+F10); a right click is handled in WM_RBUTTONUP.
            if lp.0 as i32 != -1 {
                return Some(LRESULT(0));
            }
            let sel = selected_indices();
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            if let Some(&i) = sel.first() {
                item_menu(to_screen(icon_center(i)), shift);
            } else {
                let wa = work_area();
                desk_background_menu(POINT { x: wa.left + 40, y: wa.top + 40 });
            }
        }
        WM_KEYDOWN => {
            if !on_key(wp.0 as u32) {
                return None;
            }
        }
        WM_SYSKEYDOWN if wp.0 == VK_RETURN.0 as usize => verb_on_selection("properties"),
        WM_DESK_LAYER => draw_layer(),
        WM_DESK_NOTIFY => on_notify(wp, lp),
        WM_DESK_RENAME_END => end_rename(wp.0 != 0),
        WM_TIMER if wp.0 == T_DESK_RELOAD => {
            let _ = unsafe { KillTimer(Some(desk_hwnd()), T_DESK_RELOAD) };
            desk_icons_update();
        }
        WM_DPICHANGED => {
            schedule_reload(100);
            return None;
        }
        WM_SETTINGCHANGE => {
            // The icon title font, icon metrics or ShellState (hidden extensions) changed.
            let w = wp.0 as u32;
            if w == SPI_SETICONTITLELOGFONT.0 || w == SPI_SETICONMETRICS.0 || w == 0 {
                schedule_reload(300);
            }
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
