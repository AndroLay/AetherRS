//! The colour of the screens. First `SetDeviceGammaRamp` for each monitor, which costs nothing once it is set. When a driver
//! or HDR refuses that, the full-screen effect of Windows' magnifier; never both at once.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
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

#[link(name = "gdi32")]
extern "system" {
    fn SetDeviceGammaRamp(hdc: *mut c_void, lp_ramp: *const c_void) -> i32;
}

struct RampApplyCtx {
    ramp: [[u16; 256]; 3],
    ok_count: i32,
    fail_count: i32,
}

unsafe extern "system" fn mon_enum_cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
    let ctx = &mut *(data.0 as *mut RampApplyCtx);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
        let dc = CreateDCW(PCWSTR::null(), PCWSTR(mi.szDevice.as_ptr()), PCWSTR::null(), None);
        if !dc.0.is_null() {
            let ok = SetDeviceGammaRamp(dc.0, ctx.ramp.as_ptr() as *const c_void) != 0;
            let _ = DeleteDC(dc);
            if ok {
                ctx.ok_count += 1;
            } else {
                ctx.fail_count += 1;
            }
        }
    }
    BOOL(1)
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
    let mut ramp = [[0u16; 256]; 3];
    for i in 0..256 {
        let base = (i as f32) * 256.0;
        ramp[0][i] = (base * r).round().clamp(0.0, 65535.0) as u16;
        ramp[1][i] = (base * g).round().clamp(0.0, 65535.0) as u16;
        ramp[2][i] = (base * b).round().clamp(0.0, 65535.0) as u16;
    }
    let mut ctx = RampApplyCtx { ramp, ok_count: 0, fail_count: 0 };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_enum_cb), LPARAM(&mut ctx as *mut RampApplyCtx as isize));
    }
    if ctx.ok_count > 0 && ctx.fail_count == 0 {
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
