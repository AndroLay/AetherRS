//! Task View: opening, closing, its animation, menus, and renaming a desktop.

use std::time::Instant;
use windows::Win32::Graphics::Dwm::DwmRegisterThumbnail;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::win::{s, sf, sync_popup_menu_theme};
use crate::features::panel::panel_close;
use crate::features::task_requests::{TK_MSG, TK_TASKVIEW, VD_MAX};
use crate::features::wallpaper::desk_picture;
use super::alttab::{at_reset_sticky, sw_boost_set};
use super::cards::ov_collect;
use super::draw::{ov_item_h, ov_layout, ov_offset, ov_rc, ov_render};
use super::input::ov_post_close;
use super::state::{OV_SWITCH, OV_TV, TKT_FOCUS, lists, ov};
use super::thumbs::{ov_thumb_props_alpha, ov_thumbs, ov_unthumb, tv_desktop_source, tv_sync_thumbs};
use super::window::{TV_DRAW, ov_close, ov_make_wnd, tk_post};

/// works out the layout of Task View's window and desktop cards again.
pub(super) fn tv_relayout() {
    if ov().mode.get() != OV_TV {
        return;
    }
    ov_unthumb();
    super::desktops::vd_scan();
    ov_collect();
    let rc = ov().rc.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let cnt = super::desktops::vd_count();
    let nd = if cnt < VD_MAX { cnt + 1 } else { cnt };
    let gap = s(16.0);
    let max_cw = ((wi - s(80.0) - (nd - 1).max(0) * gap) / nd.max(1)).clamp(s(132.0), s(212.0));
    let cw = max_cw;
    let ih = ((cw - s(12.0)) as f32 * hi as f32 / wi.max(1) as f32) as i32;
    let ch = ih + s(6.0) + s(30.0);
    let mut x = (wi - (nd * cw + (nd - 1) * gap)) / 2;
    let y = s(24.0);
    {
        let mut dk = ov().desks.borrow_mut();
        for r in dk.iter_mut() {
            *r = ov_rc(0, 0, 0, 0); // SetRectEmpty
        }
        for k in 0..nd.max(0) as usize {
            dk[k] = ov_rc(x, y, x + cw, y + ch);
            x += cw + gap;
        }
    }
    let top = (y + ch + s(34.0)) as f32;
    let side = sf(56.0);
    let bottom = sf(48.0);
    let (gw, gh) = ov_layout(wi as f32 - 2.0 * side, hi as f32 - top - bottom, sf(240.0));
    ov_offset(
        ((wi as f32 - gw) / 2.0) as i32,
        (top + (hi as f32 - top - bottom - gh) / 2.0) as i32,
    );
    let n = lists().items.borrow().len() as i32;
    if ov().sel.get() >= n {
        ov().sel.set(n - 1);
    }
    ov().hot.set(-1);
    desk_picture::cards_want(cnt, || tk_post(TK_TASKVIEW, TV_DRAW));
    ov_thumbs();
    ov_render();
}

/// opens Task View on the active window's screen.
pub(super) fn tv_open() {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    if ov().mode.get() == OV_SWITCH {
        ov_close();
        at_reset_sticky(); // Win+Tab closes a sticky Alt+Tab panel: its state is reset too
    }
    if ov().mode.get() == OV_TV {
        if ov().phase.get() == 2 {
            // Re-open smoothly mid-exit animation!
            ov().phase.set(1);
            ov().anim_from.set(ov().anim_p.get());
            ov().anim_t0.set(Some(Instant::now()));
            ov().close_to.set(None);
            tv_anim_kick();
        }
        return;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let fg = unsafe { GetForegroundWindow() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    ov().rc.set(mi.rcMonitor);
    ov().mode.set(OV_TV);
    ov().sel.set(0);
    ov().hot.set(-1);
    ov().desk_hot.set(-1);
    let anim_on = aether_core::anim::is_enabled();
    ov().phase.set(if anim_on { 1 } else { 0 });
    ov().anim_from.set(0.0);
    ov().anim_p.set(if anim_on { 0.0 } else { 1.0 });
    ov().anim_t0.set(anim_on.then(Instant::now));
    ov().close_to.set(None);
    ov().slide_t0.set(None);
    ov().slide_dir.set(0);

    let bg = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    let ui = ov_make_wnd(WS_EX_LAYERED);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    ov().bg.set(bg);
    ov().ui.set(ui);
    ov().th.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        return;
    }
    let desk = tv_desktop_source();
    let mut bg_th: isize = 0;
    if !bg.0.is_null() && !desk.0.is_null() {
        if let Ok(v) = unsafe { DwmRegisterThumbnail(bg, desk) } {
            bg_th = v;
        }
    }
    ov().bg_thumb.set(bg_th);
    if bg_th != 0 {
        let mut ds = RECT::default();
        let _ = unsafe { GetWindowRect(desk, &mut ds) };
        let rc = ov().rc.get();
        let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);
        let dst = ov_rc(0, 0, rc.right - rc.left, rc.bottom - rc.top);
        ov_thumb_props_alpha(bg_th, dst, Some(&src), false, true, if anim_on { 0 } else { 255 });
    }
    if !bg.0.is_null() {
        let _ = unsafe { ShowWindow(bg, SW_SHOWNA) };
    }
    tv_relayout();
    unsafe {
        let _ = ShowWindow(ui, SW_SHOW);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetForegroundWindow(ui); // Esc, arrows, Enter
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        if !bg.0.is_null() {
            let _ = SetWindowPos(bg, Some(ui), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    if anim_on {
        tv_anim_kick();
    }
}

fn tv_finish_close(activate: Option<HWND>) {
    ov_close();
    match activate {
        Some(a) if !a.0.is_null() && unsafe { IsWindow(Some(a)) }.as_bool() => crate::shell::other_windows::activate_window(a),
        _ => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                unsafe { SetTimer(Some(tk), TKT_FOCUS as usize, 30, None) };
            }
        }
    }
}

/// closes the overlay with a smooth transition; the focus goes to `activate`, if any.
pub(super) fn tv_close(activate: Option<HWND>) {
    if ov().mode.get() != OV_TV {
        return;
    }
    if !aether_core::anim::is_enabled() {
        tv_finish_close(activate);
        return;
    }
    if ov().phase.get() == 2 {
        if activate.is_some() {
            ov().close_to.set(activate);
        }
        return;
    }
    ov().phase.set(2);
    ov().anim_from.set(ov().anim_p.get());
    ov().anim_t0.set(Some(Instant::now()));
    ov().close_to.set(activate);
    tv_anim_kick();
}

/// opens or closes Task View (on Win+Tab, or a gesture).
pub fn tv_toggle() {
    if !SHELL_MODE.get() || TK_MSG.get().0.is_null() {
        return;
    }
    if ov().mode.get() == OV_TV {
        tv_close(None);
    } else {
        tv_open();
    }
}

/// Is Task View open?
pub fn tv_is_open() -> bool {
    ov().mode.get() == OV_TV
}

/// The overlay's mode (`OV_NONE` / `OV_SWITCH` / `OV_TV`); read by the diagnosis.
pub fn ov_mode() -> i32 {
    ov().mode.get()
}

/// a window card's right-click menu (move to another desktop, or close the window).
pub(super) fn tv_menu(i: i32, pt: POINT) {
    let h = ov_item_h(i);
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let cnt = super::desktops::vd_count();
    let cur = super::desktops::vd_current();
    for k in 0..cnt {
        if k == cur {
            continue;
        }
        let t = to_wide_z(&format!("Desktop {}", k + 1));
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + k) as usize, pcw(&t)) };
    }
    if cnt < VD_MAX {
        let t = to_wide_z("New desktop");
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + cnt) as usize, pcw(&t)) };
    }
    let t_pindah = to_wide_z("Move to");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, pcw(&t_pindah)) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let everywhere = super::desktops::vd_everywhere(h);
    let mark = if everywhere { MF_STRING | MF_CHECKED } else { MF_STRING };
    // SAFETY: a menu of our own and a fixed text.
    let _ = unsafe { crate::lang::AppendMenuW(m, mark, 2, w!("Show on all desktops")) };
    let close_text = to_wide_z("Close window");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, 1, pcw(&close_text)) };
    let c = crate::shell::menu::track_menu(m, ov().ui.get(), pt, false);
    let _ = unsafe { DestroyMenu(m) };
    if ov().mode.get() != OV_TV {
        return;
    }
    if c == 1 {
        ov_post_close(h);
    } else if c == 2 {
        if !super::desktops::vd_set_everywhere(h, !everywhere) {
            crate::shell::toast::hk_toast("Windows doesn't allow this for a program that runs as administrator", 0xE783);
        }
    } else if c >= 100 {
        super::desktops::vd_move(h, c - 100);
        let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
        tv_relayout();
    }
}

/// Right-click menu on a Virtual Desktop card in Task View (Rename / Close).
pub(super) fn tv_desk_menu(desk_idx: i32, pt: POINT) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let cnt = super::desktops::vd_count();
    let cmd = unsafe {
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 1, w!("Rename desktop..."));
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 3, w!("Choose a picture for this desktop..."));
        if desk_picture::has(desk_idx) {
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 4, w!("Same picture as the others"));
        }
        if cnt > 1 {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 2, w!("Close desktop"));
        }
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, ov().ui.get(), None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 1 {
        tv_rename_start(desk_idx);
    } else if cmd == 2 && cnt > 1 {
        super::desktops::vd_close(desk_idx);
        tv_relayout();
    } else if cmd == 3 {
        tv_close(None);
        crate::shell::open::open_aether_settings(Some(&format!("--desk-picture={desk_idx}")));
    } else if cmd == 4 {
        desk_picture::clear(desk_idx);
    }
}

pub(super) fn tv_rename_start(desk_idx: i32) {
    if desk_idx < 0 || desk_idx >= super::desktops::vd_count() {
        return;
    }
    let cur = super::desktops::vd_name(desk_idx);
    *lists().rename_text.borrow_mut() = cur;
    ov().rename_desk.set(desk_idx);
    ov_render();
}

pub(super) fn tv_rename_commit() {
    let idx = ov().rename_desk.replace(-1);
    if idx >= 0 {
        let val = lists().rename_text.borrow().clone();
        super::desktops::vd_set_name(idx, &val);
        ov_render();
    }
}

pub(super) fn tv_rename_cancel() {
    if ov().rename_desk.replace(-1) >= 0 {
        ov_render();
    }
}

/// Compute eased animation parameters `(bg_p, strip_dy, card_scale, card_dy, card_dx, alpha_f)` for Task View.
pub(super) fn tv_anim_params(card_idx: usize) -> (f32, f32, f32, f32, f32, f32) {
    let p = ov().anim_p.get().clamp(0.0, 1.0);
    let phase = ov().phase.get();
    let quality = aether_core::anim::preset() == aether_core::anim::AnimPreset::Quality;
    let eased = if phase == 2 {
        // Smooth ease-in-out on exit
        p * p * (3.0 - 2.0 * p)
    } else if quality {
        // Crisp quintic ease-out on enter
        let inv = 1.0 - p;
        1.0 - inv * inv * inv * inv * inv
    } else {
        let inv = 1.0 - p;
        1.0 - inv * inv * inv
    };
    let card_p = if phase == 1 && quality && p < 0.999 {
        let delay = (card_idx.min(8) as f32) * 0.032;
        let local = ((p - delay) / (1.0 - delay).max(0.1)).clamp(0.0, 1.0);
        let inv = 1.0 - local;
        1.0 - inv * inv * inv * inv
    } else {
        eased
    };
    let strip_dy = -(1.0 - eased) * sf(24.0);
    let card_scale = 0.91 + 0.09 * card_p;
    let card_dy = (1.0 - card_p) * sf(22.0);
    let mut card_dx = 0.0f32;
    let mut sw_alpha = 1.0f32;
    if let Some(st0) = ov().slide_t0.get() {
        let sw_dur = if quality { 190.0 } else { 115.0 };
        let sp = (st0.elapsed().as_secs_f32() * 1000.0 / sw_dur).clamp(0.0, 1.0);
        let inv = 1.0 - sp;
        let se = 1.0 - inv * inv * inv;
        card_dx = ov().slide_dir.get() as f32 * (1.0 - se) * sf(38.0);
        sw_alpha = 0.30 + 0.70 * se;
    }
    (eased, strip_dy, card_scale, card_dy, card_dx, (card_p * sw_alpha).clamp(0.0, 1.0))
}

/// Start or update the Task View enter/exit/desktop-switch animation timer.
pub(super) fn tv_anim_kick() {
    let tk = TK_MSG.get();
    if tk.0.is_null() {
        return;
    }
    sw_boost_set(true);
    aether_core::anim::beat(tk, TKT_TVANIM as usize);
}

/// Advance Task View enter/exit/desktop-switch animation one frame.
pub(super) fn tv_anim_tick() {
    if ov().mode.get() != OV_TV {
        sw_boost_set(false);
        return;
    }
    let quality = aether_core::anim::preset() == aether_core::anim::AnimPreset::Quality;
    let mut keep_going = false;

    let phase = ov().phase.get();
    if phase == 1 || phase == 2 {
        let dur = if phase == 1 {
            if quality { 235.0 } else { 130.0 }
        } else if quality {
            165.0
        } else {
            95.0
        };
        let elapsed = ov().anim_t0.get().map_or(dur, |t0| t0.elapsed().as_secs_f32() * 1000.0);
        let t = (elapsed / dur).clamp(0.0, 1.0);
        let from = ov().anim_from.get();
        let target = if phase == 1 { 1.0 } else { 0.0 };
        let p = from + (target - from) * t;
        ov().anim_p.set(p);
        if t < 1.0 {
            keep_going = true;
        } else {
            ov().phase.set(0);
            ov().anim_t0.set(None);
            if phase == 2 {
                let target_win = ov().close_to.get();
                ov().close_to.set(None);
                tv_finish_close(target_win);
                return;
            }
        }
    }

    if let Some(st0) = ov().slide_t0.get() {
        let sw_dur = if quality { 190.0 } else { 115.0 };
        if st0.elapsed().as_secs_f32() * 1000.0 < sw_dur {
            keep_going = true;
        } else {
            ov().slide_t0.set(None);
            ov().slide_dir.set(0);
        }
    }

    tv_sync_thumbs();
    ov_render();

    if keep_going {
        tv_anim_kick();
    } else {
        sw_boost_set(false);
    }
}

/// Timer of Task View's opening, closing and desktop changes (`TV_ANIM`).
pub(super) const TKT_TVANIM: i32 = 7;
