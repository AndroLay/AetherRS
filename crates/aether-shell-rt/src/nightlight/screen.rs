//! The colour of the screens. First the gamma ramp of each monitor (`screen_tint`), which costs nothing once it is set. When a driver
//! or HDR refuses that, the full-screen effect of Windows' magnifier; never both at once.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use aether_shell_core::screen_tint;
use windows::Win32::UI::Magnification::{MagInitialize, MagSetFullscreenColorEffect, MAGCOLOREFFECT};

use super::state::{kelvin_rgb, strength_to_kelvin, Tint};

static MAG_ACTIVE: AtomicBool = AtomicBool::new(false);
static MAG_INIT: AtomicBool = AtomicBool::new(false);

pub fn show(t: Tint) {
    match t {
        Tint::Now(on, strength) => now(on, strength),
        Tint::Fade(on, strength) => fade(on, strength),
    }
}

fn apply_mag_fallback(r: f32, g: f32, b: f32, active: bool) {
    unsafe {
        if !active && !MAG_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        if !MAG_INIT.load(Ordering::Relaxed) {
            if MagInitialize().as_bool() {
                MAG_INIT.store(true, Ordering::Relaxed);
            } else {
                return;
            }
        }
        let eff = MAGCOLOREFFECT {
            transform: [
                r, 0.0, 0.0, 0.0, 0.0,
                0.0, g, 0.0, 0.0, 0.0,
                0.0, 0.0, b, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        };
        let _ = MagSetFullscreenColorEffect(&eff);
        MAG_ACTIVE.store(active, Ordering::Relaxed);
    }
}

/// The tint that is on the screens now, and the change that is allowed to go on.
static SHOWN: Mutex<(f32, f32, f32)> = Mutex::new((1.0, 1.0, 1.0));
static CHANGE: AtomicU32 = AtomicU32::new(0);

fn wanted(enabled: bool, strength: i32) -> (f32, f32, f32) {
    if enabled { kelvin_rgb(strength_to_kelvin(strength)) } else { (1.0, 1.0, 1.0) }
}

/// At once: while a slider is dragged, and after something else has reset the screens.
pub fn now(enabled: bool, strength: i32) {
    let turn = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    put_tint(wanted(enabled, strength), turn);
}

/// Over half a second, so the eyes can follow. A newer change ends an older one where it is.
pub fn fade(enabled: bool, strength: i32) {
    let to = wanted(enabled, strength);
    let turn = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    let ms = aether_core::anim::scale_ms(500.0);
    if ms <= 0.0 {
        return put_tint(to, turn);
    }
    let started = std::thread::Builder::new().name("nightlight".into()).stack_size(128 * 1024).spawn(move || {
        let from = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = std::time::Instant::now();
        loop {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0);
            let e = p * p * (3.0 - 2.0 * p);
            let mix = |a: f32, b: f32| a + (b - a) * e;
            put_tint((mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)), turn);
            if p >= 1.0 || CHANGE.load(Ordering::SeqCst) != turn {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });
    if started.is_err() {
        put_tint(to, turn);
    }
}

/// At the end of the shell: the ramp would stay after the process. A fade that still runs stops where it is.
pub fn end() {
    let turn = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    let shown = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if shown != (1.0, 1.0, 1.0) {
        put_tint((1.0, 1.0, 1.0), turn);
    }
}

/// `SHOWN` is held on purpose while Windows is called, so changes reach the screens in their order. Nothing here may touch
/// the feature's `State`.
fn put_tint((r, g, b): (f32, f32, f32), turn: u32) {
    // One at a time; what is out of date by now is left out.
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if CHANGE.load(Ordering::SeqCst) != turn {
        return;
    }
    *shown = (r, g, b);
    let enabled = (r, g, b) != (1.0, 1.0, 1.0);
    let (done, refused) = screen_tint::set(r, g, b);
    if done > 0 && refused == 0 {
        // Gamma ramp succeeded cleanly on all monitors; clear any prior magnification fallback.
        if MAG_ACTIVE.load(Ordering::Relaxed) {
            apply_mag_fallback(1.0, 1.0, 1.0, false);
        }
    } else {
        // Fallback for GPU/HDR drivers that block SetDeviceGammaRamp.
        apply_mag_fallback(r, g, b, enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_that_is_out_of_date_leaves_the_screens_alone() {
        let old = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
        CHANGE.fetch_add(1, Ordering::SeqCst);
        put_tint((1.0, 0.5, 0.25), old);
        assert_eq!(*SHOWN.lock().unwrap(), (1.0, 1.0, 1.0));
    }
}
