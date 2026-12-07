//! High-refresh-rate (60Hz–240Hz+) frame pacing, animation presets (`Quality` / `Performance` / `Off`),
//! and easing primitives shared across AetherRS.
//!
//! - `AnimPreset`:
//!   - `Off` (0): disables all UI animations (0 ms, zero timers, zero timer boost).
//!   - `Performance` (1): crisp, fast, lightweight transitions (default).
//!   - `Quality` (2): rich, satisfying springy/fluid transitions on every surface at native monitor Hz.
//! - `frame_ms()`: queries the active display's refresh rate (cached 5 s) and returns `4..=16 ms`.
//! - `boost_begin()` / `boost_end()`: reference-counted `timeBeginPeriod(1)` / `timeEndPeriod(1)`
//!   active ONLY while an animation is running (zero idle CPU / battery overhead).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
use windows::Win32::System::SystemInformation::GetTickCount64;

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum AnimPreset {
    Off = 0,
    Performance = 1,
    Quality = 2,
}

static PRESET: AtomicU8 = AtomicU8::new(AnimPreset::Performance as u8);
static CACHED_MS: AtomicU32 = AtomicU32::new(8);
static CACHED_AT: AtomicU64 = AtomicU64::new(0);
static BOOST_REF: AtomicU32 = AtomicU32::new(0);

pub fn preset() -> AnimPreset {
    match PRESET.load(Ordering::Relaxed) {
        0 => AnimPreset::Off,
        2 => AnimPreset::Quality,
        _ => AnimPreset::Performance,
    }
}

pub fn set_preset(p: AnimPreset) {
    PRESET.store(p as u8, Ordering::Relaxed);
}

pub fn set_preset_str(s: &str) {
    let t = s.trim();
    let p = if t.eq_ignore_ascii_case("off") || t == "0" {
        AnimPreset::Off
    } else if t.eq_ignore_ascii_case("quality") || t == "2" {
        AnimPreset::Quality
    } else {
        AnimPreset::Performance
    };
    set_preset(p);
}

#[inline]
pub fn is_enabled() -> bool {
    preset() != AnimPreset::Off
}

#[inline]
pub fn is_quality() -> bool {
    preset() == AnimPreset::Quality
}

/// Scale a base duration in ms according to the active preset (Off -> 0, Performance -> 1.0x, Quality -> 1.25x).
#[inline]
pub fn scale_ms(base_ms: f32) -> f32 {
    match preset() {
        AnimPreset::Off => 0.0,
        AnimPreset::Performance => base_ms,
        AnimPreset::Quality => base_ms * 1.25,
    }
}

/// Returns the ideal animation timer interval in milliseconds matching the current monitor refresh rate.
pub fn frame_ms() -> u32 {
    let now = unsafe { GetTickCount64() };
    let last = CACHED_AT.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 5_000 {
        return CACHED_MS.load(Ordering::Relaxed);
    }
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let hz = if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() }
        && dm.dmDisplayFrequency >= 30
        && dm.dmDisplayFrequency <= 1000
    {
        dm.dmDisplayFrequency
    } else {
        60
    };
    let ms = (1000 / hz).clamp(4, 16);
    CACHED_MS.store(ms, Ordering::Relaxed);
    CACHED_AT.store(now, Ordering::Relaxed);
    ms
}

/// Raise Windows timer resolution to 1 ms while an animation is active.
pub fn boost_begin() {
    if !is_enabled() {
        return;
    }
    if BOOST_REF.fetch_add(1, Ordering::AcqRel) == 0 {
        unsafe {
            timeBeginPeriod(1);
        }
    }
}

/// Release one active animation reference; restores default OS timer resolution when count reaches 0.
pub fn boost_end() {
    loop {
        let cur = BOOST_REF.load(Ordering::Acquire);
        if cur == 0 {
            return;
        }
        if BOOST_REF
            .compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            if cur == 1 {
                unsafe {
                    timeEndPeriod(1);
                }
            }
            return;
        }
    }
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
pub fn ease_out_quart(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

/// Subtle spring overshoot ease-out used in `Quality` mode for satisfying tactile pop.
#[inline]
pub fn ease_out_back(t: f32, overshoot: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let u = t - 1.0;
    1.0 + (overshoot + 1.0) * u * u * u + overshoot * u * u
}

/// Panel easing curve adapting to active preset: Quality = gentle spring, Performance = quartic ease-out, Off = instant.
#[inline]
pub fn ease_panel(t: f32) -> f32 {
    match preset() {
        AnimPreset::Off => 1.0,
        AnimPreset::Performance => ease_out_quart(t),
        AnimPreset::Quality => ease_out_back(t, 0.42),
    }
}

/// Frame-rate-independent exponential smoothing (`dt` in seconds).
#[inline]
pub fn exp_smooth(cur: f32, target: f32, speed: f32, dt: f32) -> f32 {
    if !is_enabled() {
        return target;
    }
    let spd = if is_quality() { speed * 0.82 } else { speed };
    let alpha = 1.0 - (-spd * dt.clamp(0.001, 0.05)).exp();
    cur + (target - cur) * alpha
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_endpoints() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_quart(0.0), 0.0);
        assert_eq!(ease_out_quart(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.8);
    }

    #[test]
    fn frame_ms_in_bounds() {
        let ms = frame_ms();
        assert!((4..=16).contains(&ms));
    }
}
