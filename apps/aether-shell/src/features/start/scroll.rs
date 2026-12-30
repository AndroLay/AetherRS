//! Smooth scrolling of the left column.

use windows::Win32::System::WindowsProgramming::MulDiv;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_START};
use aether_shell_rt::ids::T_ALLSCROLL;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::{MSG, s, w12_invalidate};
use super::state::{START, ST_Q_LEN};

/// Where the left column is and where it goes.
pub(super) struct ScrollState {
    /// Smooth unified scrolling (browser-grade responsive smoothing + momentum)
    pub(super) at: Cell<f32>,
    pub(super) target: Cell<f32>,
}

impl ScrollState {
    pub(super) const fn new() -> Self {
        Self {
            at: Cell::new(0.0),
            target: Cell::new(0.0),
        }
    }
}

static ST_ALL_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
static ST_ALL_ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_WHEEL_LAST: SyncCell<Cell<Option<std::time::Instant>>> = SyncCell::new(Cell::new(None));
static ST_WHEEL_STREAK: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

pub(super) fn all_apps_anim_active() -> bool {
    ST_ALL_ANIM_ON.get()
}

pub(super) fn unified_max_scroll() -> f32 {
    (START.content_height.get() - START.view_height.get()).max(0.0)
}

fn all_anim_set(on: bool) {
    let was = ST_ALL_ANIM_ON.get();
    if on && !was {
        ST_ALL_ANIM_ON.set(true);
        ST_ALL_CLOCK.start();
        aether_core::anim::boost_begin();
        aether_core::anim::beat(MSG.get(), T_ALLSCROLL as usize);
    } else if !on && was {
        ST_ALL_ANIM_ON.set(false);
        aether_core::anim::beat_end(MSG.get(), T_ALLSCROLL as usize);
        aether_core::anim::boost_end();
    }
}

pub(super) fn all_scroll_to(t: i32) {
    let max_s = unified_max_scroll();
    let tf = (t as f32).clamp(0.0, max_s);
    START.scroll.target.set(tf);
    if !aether_core::anim::is_enabled() {
        START.scroll.at.set(tf);
        START.all_scroll.set(tf.round() as i32);
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
        return;
    }
    if (tf - START.scroll.at.get()).abs() > 0.25 {
        let was_active = ST_ALL_ANIM_ON.get();
        all_anim_set(true);
        if !was_active {
            all_apps_tick();
        }
    }
}

pub(super) fn all_scroll_reset() {
    all_anim_set(false);
    START.all_scroll.set(0);
    START.scroll.at.set(0.0);
    START.scroll.target.set(0.0);
}

pub fn all_apps_tick() {
    let open = PANEL_OPEN.get() == PN_START && ST_Q_LEN.get() == 0 && !PAN.get().0.is_null();
    if !open {
        all_anim_set(false);
        return;
    }
    let dt_s = (ST_ALL_CLOCK.step() / 1000.0).clamp(0.001, 0.05);
    let cur = START.scroll.at.get();
    let tgt = START.scroll.target.get().clamp(0.0, unified_max_scroll());
    let diff = tgt - cur;
    // Snappy browser-like smoothing (28.0 vs sluggish 16.0) so fast wheel flicks respond immediately.
    let next = if diff.abs() <= 0.5 || !aether_core::anim::is_enabled() {
        tgt
    } else {
        aether_core::anim::exp_smooth(cur, tgt, 28.0, dt_s)
    };
    START.scroll.at.set(next);
    START.all_scroll.set(next.round() as i32);
    if (next - tgt).abs() <= 0.5 {
        START.scroll.at.set(tgt);
        START.all_scroll.set(tgt.round() as i32);
        all_anim_set(false);
    }
    let _ = w12_invalidate(PAN.get(), None, false);
}

pub fn start_wheel(delta: i32) {
    if ST_Q_LEN.get() != 0 || START.folders.open.get() >= 0 {
        return;
    }
    // Browser-style adaptive wheel acceleration: rapid consecutive flicks accelerate smoothly
    // while single precision notches stay exact.
    let now = std::time::Instant::now();
    let fast = ST_WHEEL_LAST
        .get()
        .is_some_and(|t| now.duration_since(t).as_millis() < 95);
    let streak = if fast {
        ST_WHEEL_STREAK.get().saturating_add(1).min(8)
    } else {
        0
    };
    ST_WHEEL_LAST.set(Some(now));
    ST_WHEEL_STREAK.set(streak);
    let accel_num = match streak {
        0 => 10,
        1..=2 => 14,
        3..=5 => 19,
        _ => 24,
    };
    let base_step = s(56.0);
    let moved = unsafe { MulDiv(delta, base_step * 2 * accel_num / 10, WHEEL_DELTA as i32) };
    let base = if (START.scroll.target.get() - START.scroll.at.get()).abs() > 0.5 {
        START.scroll.target.get().round() as i32
    } else {
        START.all_scroll.get()
    };
    all_scroll_to(base - moved);
}
