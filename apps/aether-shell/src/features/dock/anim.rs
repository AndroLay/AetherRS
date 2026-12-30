//! The movement of the taskbar: one timer, which stops when everything stands still.

use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::{ITEMS, PILLS, Pill};
use aether_shell_rt::win::w12_update;
use crate::features::dock::state::{ANIM_ON, BOUNCE_KEY, BOUNCE_START, DOCK_HX, SETTLE_K};

/// The widget being pressed or dragged; -1 = none.
use crate::sync::SyncCell;
use aether_shell_rt::bar::{MAXPILLS, NITEMS};
use aether_shell_rt::win::MSG;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::bar::{IT_APP, NBOTTOM};
use aether_shell_rt::win::w12_invalidate;
use crate::features::dock::state::{DRAG_ITEM, DRAG_ON};
use aether_shell_rt::bar::HOT;
use aether_shell_rt::ids::T_ANIM;

/// Goes towards `target` by `step` without passing it (hover and active animations).
fn approach(v: f32, target: f32, step: f32) -> f32 {
    if v < target {
        if v + step > target { target } else { v + step }
    } else if v - step < target {
        target
    } else {
        v - step
    }
}

/// Marks pill `pill` to be drawn again. An index out of range is ignored.
pub(crate) fn mark(dirty: &mut [bool], pill: i32) {
    if pill >= 0 {
        if let Some(d) = dirty.get_mut(pill as usize) {
            *d = true;
        }
    }
}

/// Called by the timer `T_ANIM`, which stops when everything is done. Time between two steps, so everything moves at
/// the same speed on 60 and on 240 Hz.
static ANIM_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());

pub fn anim_step() {
    // Animations off: every value jumps straight to its target.
    let anim = aether_core::anim::is_enabled();
    let dt = ANIM_CLOCK.step();
    let step: f32 = if anim { dt / 110.0 } else { 1.0 };
    let glide = aether_core::anim::part_in(0.35, dt);
    let mut busy = false;
    let mut dirty = [false; MAXPILLS as usize];
    let n = NITEMS.get().max(0) as usize;
    let hot = HOT.get();
    let drag_on = DRAG_ON.get();
    let drag_item = DRAG_ITEM.get();
    let drag_pill = super::drag::DRAG_PILL.get();

    // Work out the drag target first: `drag_target_x` reads ITEMS, so it can't be inside a borrow_mut.
    let targets: Vec<f32> = {
        let items = ITEMS.borrow();
        (0..n)
            .map(|i| {
                let pill = items.get(i).map_or(-1, |it| it.pill);
                let x = items.get(i).map_or(0.0, |it| it.x);
                if drag_on && pill == drag_pill { super::drag::drag_target_x(i as i32) } else { x }
            })
            .collect()
    };

    {
        let mut items = ITEMS.borrow_mut();
        let apps = APPS.borrow();
        let n = n.min(items.len());

        // hover: the icon under the pointer grows
        for (i, it) in items.iter_mut().enumerate().take(n) {
            let target = if i as i32 == hot { 1.0 } else { 0.0 };
            if it.hov != target {
                it.hov = approach(it.hov, target, step);
                if it.hov != target {
                    busy = true;
                }
                mark(&mut dirty, it.pill);
            }
        }

        // active mark: widens and changes color when the program gets the focus
        for it in items.iter_mut().take(n) {
            let focused = it.ty == IT_APP && apps.get(it.app as usize).map_or(false, |a| a.fg);
            let target = if focused { 1.0 } else { 0.0 };
            if it.act != target {
                it.act = approach(it.act, target, step);
                if it.act != target {
                    busy = true;
                }
                mark(&mut dirty, it.pill);
            }
        }

        // drag: items slide to their new slot
        for (i, it) in items.iter_mut().enumerate().take(n) {
            let target = targets[i];
            if drag_on && i as i32 == drag_item {
                if it.dx != target {
                    it.dx = target;
                    mark(&mut dirty, it.pill);
                }
                continue;
            }
            if anim && (it.dx - target).abs() > 0.3 {
                it.dx += (target - it.dx) * glide;
                busy = true;
                mark(&mut dirty, it.pill);
            } else if it.dx != target {
                it.dx = target;
                mark(&mut dirty, it.pill);
            }
        }
    }

    // an icon that was just dropped: its scale quickly goes back to normal and stops
    let mut k = SETTLE_K.get();
    if k > 0.0 {
        k *= if anim { 1.0 - aether_core::anim::part_in(0.3, dt) } else { 0.0 };
        if k < 0.01 {
            k = 0.0;
        } else {
            busy = true;
        }
        SETTLE_K.set(k);
        mark(&mut dirty, drag_pill);
    }

    // Smooth 60fps envelope & cursor glide for Full Dock magnification (both Fixed and Dynamic length).
    if aether_shell_rt::prefs::BAR_ZOOM.get() == 2 {
        let hp = crate::features::dock::state::DOCK_HPILL.get();
        let hx = DOCK_HX.get();
        let (side_p, head_p) = crate::features::bar_place::dock_mag_pad(hp);
        let active = hp >= 0 && hp < NBOTTOM && hx >= 0.0 && (side_p > 0 || head_p > 0) && !drag_on;
        let cur_pill = if active {
            crate::features::dock::state::DOCK_MAG_PILL.set(hp);
            hp
        } else {
            crate::features::dock::state::DOCK_MAG_PILL.get()
        };
        let speed_k = (aether_shell_rt::prefs::BAR_ZOOM_SPEED.get().clamp(50, 200) as f32) / 100.0;
        let sens_k = (aether_shell_rt::prefs::BAR_ZOOM_SENS.get().clamp(50, 150) as f32) / 100.0;
        let target_g = if active { 1.0 } else { 0.0 };
        let g0 = aether_shell_rt::bar::DOCK_MAG_GAIN.get();
        let g1 = if anim {
            let k = crate::dock_wave::toward(dt, if active { 65.0 } else { 90.0 } / speed_k);
            let n = g0 + (target_g - g0) * k;
            if (target_g - n).abs() < 0.004 { target_g } else { n }
        } else {
            target_g
        };
        let mut mac_dirty = (g1 - g0).abs() > 0.0005;
        aether_shell_rt::bar::DOCK_MAG_GAIN.set(g1);
        if active {
            let x0 = crate::features::dock::state::DOCK_MAG_X.get();
            let x1 = if !anim || x0 < 0.0 || g0 < 0.05 {
                hx
            } else {
                // Just enough to fill the pictures between two reports of the mouse.
                let k = crate::dock_wave::toward(dt, 14.0 / sens_k);
                let n = x0 + (hx - x0) * k;
                if (hx - n).abs() < 0.4 { hx } else { n }
            };
            if (x1 - x0).abs() > 0.05 {
                mac_dirty = true;
            }
            crate::features::dock::state::DOCK_MAG_X.set(x1);
        } else if g1 <= 0.001 {
            crate::features::dock::state::DOCK_MAG_X.set(-1.0);
            crate::features::dock::state::DOCK_MAG_PILL.set(-1);
        }
        if (target_g - g1).abs() > 0.004 || (active && (crate::features::dock::state::DOCK_MAG_X.get() - hx).abs() > 0.5) {
            busy = true;
        }
        if mac_dirty && cur_pill >= 0 && cur_pill < NBOTTOM {
            mark(&mut dirty, cur_pill);
        }
    } else if aether_shell_rt::bar::DOCK_MAG_GAIN.get() > 0.0 {
        aether_shell_rt::bar::DOCK_MAG_GAIN.set(0.0);
        crate::features::dock::state::DOCK_MAG_X.set(-1.0);
        crate::features::dock::state::DOCK_MAG_PILL.set(-1);
    }

    // the icon bounces when its program opens
    if !BOUNCE_KEY.borrow().is_empty() {
        let elapsed = unsafe { GetTickCount64() }.saturating_sub(BOUNCE_START.get());
        if anim && elapsed < 1500 {
            busy = true;
        } else {
            BOUNCE_KEY.borrow_mut().clear();
        }
        for d in dirty.iter_mut().take(NBOTTOM as usize) {
            *d = true;
        }
    }

    // copy first: w12_update sends WM_PAINT right away and its handler may read PILLS
    let pills: Vec<Pill> = PILLS.borrow().to_vec();
    for (p, pl) in pills.iter().enumerate().take(MAXPILLS as usize) {
        if dirty[p] && !pl.h.0.is_null() && pl.shown {
            w12_invalidate(pl.h, None, false);
            w12_update(pl.h);
        }
    }

    // the flyout slides in
    if crate::features::tray::slide_step(dt) {
        busy = true;
    }
    if !busy {
        aether_core::anim::beat_end(MSG.get(), T_ANIM as usize);
        ANIM_ON.set(false);
    }
}

/// starts the hover animation's timer when it isn't running.
pub fn start_anim() {
    if !ANIM_ON.get() {
        ANIM_ON.set(true);
        ANIM_CLOCK.start();
        aether_core::anim::beat(MSG.get(), T_ANIM as usize);
    }
}
