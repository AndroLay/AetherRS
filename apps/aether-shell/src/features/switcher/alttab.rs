//! Alt+Tab: showing it, stepping, the moving highlight, and going to the chosen window.

use std::time::Instant;
use aether_shell_rt::bar::layer_present;
use aether_shell_rt::prefs::{ALT_ANIM, ALT_STYLE};
use aether_shell_rt::prelude::*;
use crate::switcher_logic as alt;
use crate::features::panel::panel_close;
use crate::features::task_requests::TK_MSG;
use super::accessibility::ov_acc_sel_changed;
use super::alttab_draw::{SW_MOVE_MS, sw_panel_rect, sw_place, sw_present_rc};
use super::cards::{ov_collect, sw_group_items, sw_one_per_app};
use super::draw::{ov_null, ov_render};
use super::icons_blur::{sw_blur_capture, sw_load_icons};
use super::input::ov_key_input;
use super::state::{OV_SWITCH, OV_TV, SwGlide, TKT_SWSHOW, lists, ov};
use super::thumbs::{ov_thumbs, sw_thumb_alpha, sw_thumbs_follow};
use super::window::{ov_close, ov_make_wnd};

/// makes the Alt+Tab window and shows it.
pub(super) fn sw_show() {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    if ov().mode.get() != OV_SWITCH || ov().shown.get() {
        return;
    }
    let first = {
        let items = lists().items.borrow();
        match items.first() {
            Some(it) => it.h,
            None => return,
        }
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    ov().pos.set(ov().sel.get().max(0) as f32);
    ov().rc.set(sw_panel_rect(m));
    // The background is blurred before the overlay window exists, while nothing covers the screen below the panel.
    sw_blur_capture(ov().rc.get());
    let ui = ov_make_wnd(WS_EX_LAYERED | WS_EX_NOACTIVATE);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    ov().ui.set(ui);
    ov().th.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        at_reset_sticky();
        return;
    }
    ov().shown.set(true);
    sw_load_icons(); // a large icon per item (kept in icons_blur.rs) for windows without a thumbnail
    // Fade-in: starts at alpha 0 and rises with `TKT_SWFADE`. Without the timer it appears at once.
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let animate = aether_core::anim::is_enabled() && anim != alt::ANIM_NONE;
    ov().alpha.set(if animate { 0 } else { 255 });
    ov().enter.set(if animate { 0.0 } else { 1.0 });
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs(); // first, so no placeholder icon is drawn under a dimmed preview
    }
    ov_render();
    ov_thumbs(); // DWM thumbnails above the panel (th); their opacity follows the panel's fade
    sw_thumb_alpha(ov().alpha.get());
    unsafe {
        let _ = ShowWindow(ui, SW_SHOWNA);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    if !animate {
        return;
    }
    ov().fade_t0.set(Some(Instant::now()));
    sw_boost_set(true);
    aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
}

/// Duration of the panel's fade-in (ms).
const SW_FADE_MS: u32 = 120;
/// Timer of the Alt+Tab fade-in (local; `state.rs` uses ids 1–4).
pub(super) const TKT_SWFADE: i32 = 5;

/// One step of the Alt+Tab fade-in (`TKT_SWFADE`): the alpha follows the time (cubic ease-out), at the screen's
/// refresh rate.
pub(super) fn sw_fade_tick() {
    if !ov().shown.get() || ov().mode.get() != OV_SWITCH {
        ov().fade_t0.set(None);
        if ov().glide.get().is_none() {
            sw_boost_set(false);
        }
        return;
    }
    let ui = ov().ui.get();
    if ui.0.is_null() {
        return;
    }
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let base_ms = if anim == alt::ANIM_FADE { SW_FADE_MS } else { SW_MOVE_MS };
    let dur = aether_core::anim::scale_ms(base_ms as f32).max(1.0);
    let elapsed_ms = ov().fade_t0.get().map_or(dur, |t0| t0.elapsed().as_secs_f32() * 1000.0);
    let p = (elapsed_ms / dur).clamp(0.0, 1.0);
    let e = aether_core::anim::ease_out_cubic(p);
    // Moving styles are opaque early, so the movement itself is what you see.
    let a = (255.0 * if anim == alt::ANIM_FADE { e } else { (e * 1.35).min(1.0) }).round() as u8;
    ov().alpha.set(a);
    ov().enter.set(e);
    if anim == alt::ANIM_ZOOM {
        ov_render();
        ov_thumbs();
    } else {
        layer_present(ui, &sw_present_rc(), a);
        if anim == alt::ANIM_SLIDE {
            sw_thumbs_follow();
        }
    }
    sw_thumb_alpha(a);
    if p < 1.0 {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
    } else {
        ov().fade_t0.set(None);
        if ov().glide.get().is_none() && ov().roll.get().is_none() {
            sw_boost_set(false);
        }
    }
}

/// moves the Alt+Tab selection (`dir` = +1 / -1). `kb` = by keyboard (shown after 110 ms).
pub(super) fn sw_step(dir: i32, kb: bool) {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    let mode = ov().mode.get();
    if mode == OV_TV {
        // Alt+Tab in Task View: move the selection.
        let n = lists().items.borrow().len() as i32;
        if n > 0 {
            let cur = ov().sel.get().max(0);
            ov().sel.set((cur + dir + n) % n);
            ov_render();
        }
        return;
    }
    if mode != OV_SWITCH {
        // Per window (like Windows): every task window has its own card, also windows without a program. The windows
        // of a snap group (Win+arrow) also share one card, like in Windows 11.
        ov_collect();
        lists().members.borrow_mut().clear();
        // Windows arranged side by side are also one card together, in every style.
        sw_group_items();
        if ALT_STYLE.get() == alt::STYLE_ICONS {
            sw_one_per_app();
        }
        let n = lists().items.borrow().len() as i32;
        if n == 0 {
            at_reset_sticky(); // Ctrl+Alt+Tab without windows: there is no panel, so don't stay in sticky mode
            return;
        }
        ov().mode.set(OV_SWITCH);
        ov().shown.set(false);
        ov().sel.set(if n > 1 {
            if dir > 0 { 1 } else { n - 1 }
        } else {
            0
        });
        // A quick Alt+Tab (released within 110 ms) switches without drawing anything; a gesture shows the panel at
        // once.
        if kb {
            unsafe { SetTimer(Some(TK_MSG.get()), TKT_SWSHOW as usize, 110, None) };
        } else {
            sw_show();
        }
        return;
    }
    let n = lists().items.borrow().len() as i32;
    if n > 0 {
        sw_select((ov().sel.get() + dir + n) % n);
    }
    if ov().shown.get() {
        ov_render();
    }
}

/// Moves the selection to `to`. When the panel is visible, the highlight glides from the old card (`Overlay::glide`). The
/// caller draws.
pub(super) fn sw_select(to: i32) {
    let from = ov().sel.get();
    ov().sel.set(to);
    ov_acc_sel_changed();
    if !ov().shown.get() || from == to || from < 0 || to < 0 {
        ov().pos.set(to.max(0) as f32);
        return;
    }
    if alt::scrolls(ALT_STYLE.get()) {
        if aether_core::anim::is_enabled() {
            ov().roll.set(Some((ov().pos.get(), to as f32, Instant::now())));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        } else {
            ov().pos.set(to as f32);
            sw_place();
            ov_thumbs();
        }
        return;
    }
    let items = lists().items.borrow();
    if let (Some(a), Some(b)) = (items.get(from as usize), items.get(to as usize)) {
        if aether_core::anim::is_enabled() {
            ov().glide.set(Some(SwGlide { from: a.card, to: b.card, t0: Instant::now() }));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
    }
}

/// The `lp` of `TK_SW_STEP` for up/down (left and right use ±1).
pub(super) const SW_VSTEP_UP: isize = 100;
pub(super) const SW_VSTEP_DOWN: isize = 101;
/// How far apart (px) two cards may be and still count as one row.
const SW_ROW_TOL: i32 = 4;

/// Up/down: goes to the next row in that direction and picks the card whose center X is nearest. Without a row there
/// it wraps around to the other end. With only one row it moves by one card (down = next, up = previous), so that all
/// four arrows always do something. While the panel isn't visible yet (110 ms), the selection still changes and the
/// panel opens with it.
pub(super) fn sw_vstep(down: bool) {
    if ov().mode.get() != OV_SWITCH {
        return;
    }
    let cur = ov().sel.get();
    if alt::scrolls(ALT_STYLE.get()) {
        // One line of cards: up and down step like left and right.
        let n = lists().items.borrow().len() as i32;
        if n > 0 && cur >= 0 {
            sw_select((cur + if down { 1 } else { n - 1 }) % n);
            if ov().shown.get() {
                ov_render();
            }
        }
        return;
    }
    let pick = {
        let items = lists().items.borrow();
        let n = items.len();
        if cur < 0 || (cur as usize) >= n {
            return;
        }
        let c = items[cur as usize].card;
        // Vertical distance in the arrow's direction (positive = that way).
        let dy_of = |r: &RECT| if down { r.top - c.top } else { c.top - r.top };
        let mut row = i32::MAX;
        for it in items.iter() {
            let dy = dy_of(&it.card);
            if dy > SW_ROW_TOL && dy < row {
                row = dy;
            }
        }
        // `top` of the target row: the next one, or the last one at the other end (wrap).
        let target_top = if row != i32::MAX {
            Some(if down { c.top + row } else { c.top - row })
        } else {
            let edge = if down {
                items.iter().map(|it| it.card.top).min()
            } else {
                items.iter().map(|it| it.card.top).max()
            };
            edge.filter(|t| (t - c.top).abs() > SW_ROW_TOL)
        };
        match target_top {
            Some(t) => {
                let ccx = c.left + c.right;
                let mut best: Option<(i32, usize)> = None;
                for (i, it) in items.iter().enumerate() {
                    if (it.card.top - t).abs() > SW_ROW_TOL {
                        continue;
                    }
                    let dx = ((it.card.left + it.card.right) - ccx).abs();
                    if best.map_or(true, |(bd, _)| dx < bd) {
                        best = Some((dx, i));
                    }
                }
                best.map(|(_, i)| i)
            }
            // Only one row: up/down work like left/right.
            None => Some(if down { (cur as usize + 1) % n } else { (cur as usize + n - 1) % n }),
        }
    };
    if let Some(i) = pick {
        sw_select(i as i32);
        if ov().shown.get() {
            ov_render();
        }
    }
}

/// Timer of the Alt+Tab highlight (`Overlay::glide`).
pub(super) const TKT_SWGLIDE: i32 = 6;
/// Duration of the highlight's move (ms).
pub(super) const SW_GLIDE_MS: u128 = 140;
static SW_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub(super) fn sw_boost_set(on: bool) {
    let was = SW_BOOST.get();
    if on && !was {
        SW_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        SW_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

/// One step of the highlight's move (`TKT_SWGLIDE`): draws the panel; the timer is set again until `SW_GLIDE_MS` have
/// passed.
pub(super) fn sw_glide_tick() {
    if let Some((from, to, t0)) = ov().roll.get() {
        if !ov().shown.get() || ov().mode.get() != OV_SWITCH {
            ov().roll.set(None);
            return;
        }
        let ms = aether_core::anim::scale_ms(SW_MOVE_MS as f32).max(1.0);
        let t = t0.elapsed().as_secs_f32() * 1000.0 / ms;
        ov().pos.set(alt::roll(from, to, t));
        if t >= 1.0 {
            ov().roll.set(None);
            if ov().fade_t0.get().is_none() {
                sw_boost_set(false);
            }
        } else {
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
        sw_place();
        ov_thumbs();
        ov_render();
        return;
    }
    let Some(g) = ov().glide.get() else { return };
    if !ov().shown.get() || ov().mode.get() != OV_SWITCH {
        ov().glide.set(None);
        return;
    }
    let glide_ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32) as u128;
    if glide_ms == 0 || g.t0.elapsed().as_millis() >= glide_ms {
        ov().glide.set(None);
        if ov().fade_t0.get().is_none() {
            sw_boost_set(false);
        }
    } else {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
    }
    ov_render();
}

/// A mouse click picks a window and closes the panel: Alt+Tab goes back to idle (state 1 = Alt still held, 3 = sticky
/// mode).
pub(super) fn at_reset_active() {
    let mut st = ov().alt_tab.get();
    if st.state == 1 || st.state == 3 {
        st.state = 0;
        ov().alt_tab.set(st);
    }
}

/// Sticky mode (state 3) without a visible panel (no windows, Win+Tab, the window couldn't be made): back to idle.
/// Otherwise the hook would swallow every key until Enter/Space/Esc. State 1 (Alt held) is left alone on purpose.
pub(super) fn at_reset_sticky() {
    let mut st = ov().alt_tab.get();
    if st.state == 3 {
        st.state = 0;
        ov().alt_tab.set(st);
    }
}

/// Puts `others` right below `target`, one after the other, without activating them. Safe from any thread; closed or
/// minimized windows are skipped.
fn sw_restack(target: HWND, others: &[HWND]) {
    let mut after = target;
    for &g in others {
        unsafe {
            if !IsWindow(Some(g)).as_bool() || IsIconic(g).as_bool() {
                continue;
            }
            let _ = SetWindowPos(g, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        after = g;
    }
}

/// activates the selection. `alt_vk` != 0 = the Alt held back by the hook has to be released.
pub(super) fn sw_commit(alt_vk: usize) {
    let mode = ov().mode.get();
    let sel = ov().sel.get();
    let (target, group) = {
        let items = lists().items.borrow();
        if mode == OV_SWITCH && sel >= 0 && (sel as usize) < items.len() {
            let it = items[sel as usize];
            (it.h, it.gh[..it.gn as usize].to_vec())
        } else {
            (ov_null(), Vec::new())
        }
    };
    // A snap group's card: all members come to the front together (like Windows 11); the frontmost one becomes
    // active.
    for &g in group.iter().skip(1).rev() {
        if unsafe { IsWindow(Some(g)) }.as_bool() {
            unsafe {
                // Async: a frozen member must not freeze the shell.
                let _ = SetWindowPos(g, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
    if mode == OV_SWITCH {
        ov_close();
    }
    // The unused key 0xE8 first: the program doesn't open its menu bar, and this process may move the focus. Also
    // sent without Alt (sticky mode, Enter/Space), because otherwise Windows refuses the change of focus.
    let pad = [ov_key_input(0xE8, KEYBD_EVENT_FLAGS(0)), ov_key_input(0xE8, KEYEVENTF_KEYUP)];
    unsafe { SendInput(&pad, std::mem::size_of::<INPUT>() as i32) };
    if !target.0.is_null() && unsafe { IsWindow(Some(target)) }.as_bool() {
        crate::shell::other_windows::activate_window(target);
        // Activating a window of another process is asynchronous and can undo the order above, so that only one
        // member comes to the front. So put the members right below the target now, and again when the activation is
        // done.
        if group.len() > 1 {
            sw_restack(target, &group[1..]);
            let t = target.0 as isize;
            let rest: Vec<isize> = group[1..].iter().map(|g| g.0 as isize).collect();
            aether_core::background::aside("switch-order", move || {
                for ms in [60u64, 180, 400] {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    let th = HWND(t as *mut std::ffi::c_void);
                    // Stop when the user has gone to another window.
                    if unsafe { GetForegroundWindow() } != th {
                        break;
                    }
                    let others: Vec<HWND> = rest.iter().map(|&g| HWND(g as *mut std::ffi::c_void)).collect();
                    sw_restack(th, &others);
                }
            });
        }
    }
    if alt_vk != 0 {
        let ext = if alt_vk == VK_RMENU.0 as usize {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        unsafe { SendInput(&[ov_key_input(alt_vk as u16, KEYEVENTF_KEYUP | ext)], std::mem::size_of::<INPUT>() as i32) };
    }
}

/// A panel on its way out: nothing else refers to it, clicks go through it.
static SW_OUT: SyncCell<Cell<(HWND, Option<Instant>)>> = SyncCell::new(Cell::new((HWND(std::ptr::null_mut()), None)));
pub(super) const TKT_SWOUT: i32 = 8;
const SW_OUT_MS: f32 = 110.0;

pub(super) fn sw_leave(h: HWND) {
    let (old, _) = SW_OUT.replace((ov_null(), None));
    if !old.0.is_null() {
        let _ = unsafe { DestroyWindow(old) };
    }
    if h.0.is_null() {
        return;
    }
    SW_OUT.set((h, Some(Instant::now())));
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
    }
    sw_out_tick();
}

pub(super) fn sw_out_tick() {
    let (h, Some(t0)) = SW_OUT.get() else { return };
    let p = t0.elapsed().as_secs_f32() * 1000.0 / aether_core::anim::scale_ms(SW_OUT_MS).max(1.0);
    if p >= 1.0 {
        sw_leave(ov_null());
        return;
    }
    aether_core::anim::beat(TK_MSG.get(), TKT_SWOUT as usize);
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: (255.0 * (1.0 - p)) as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: only the opacity of our own layered window changes; its picture stays.
    let _ = unsafe { UpdateLayeredWindow(h, None, None, None, None, None, COLORREF(0), Some(&bf), ULW_ALPHA) };
}
