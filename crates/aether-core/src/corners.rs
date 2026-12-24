//! How round the corners of AetherRS are, for everything it draws: `[shell] corners` in percent of the usual look.
//! 0 = square.

use std::sync::atomic::{AtomicI32, Ordering};

static PART: AtomicI32 = AtomicI32::new(100);

/// Take the value from the settings; empty or nonsense = as usual.
pub fn set_str(v: &str) {
    PART.store(v.trim().parse::<i32>().unwrap_or(100).clamp(0, 100), Ordering::Relaxed);
}

pub fn part() -> i32 {
    PART.load(Ordering::Relaxed)
}

/// The radius a shape of this size is drawn with (`scale`: pixels of one DIP).
///
/// Dots, knobs, and the thin tracks of switches and sliders are round because of what they are; they stay so.
pub fn round(w: f32, h: f32, rad: f32, scale: f32) -> f32 {
    let p = part();
    let less = w.min(h);
    if p >= 100 || rad <= 0.0 {
        return rad;
    }
    let full = rad >= less / 2.0 - scale;
    if full && ((w - h).abs() <= 1.5 * scale || less <= 24.0 * scale) {
        return rad;
    }
    rad.min(less / 2.0) * p as f32 / 100.0
}

/// DWMWA_WINDOW_CORNER_PREFERENCE for windows whose corners Windows cuts: square, or round.
pub fn dwm() -> u32 {
    if part() == 0 { 1 } else { 2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_when_wanted_but_dots_stay_round() {
        assert_eq!(round(200.0, 100.0, 18.0, 1.0), 18.0);
        set_str("0");
        assert_eq!(round(200.0, 100.0, 18.0, 1.0), 0.0);
        assert_eq!(round(200.0, 60.0, 30.0, 1.0), 0.0, "a long capsule");
        assert_eq!(round(12.0, 12.0, 6.0, 1.0), 6.0, "a dot");
        assert_eq!(round(40.0, 20.0, 10.0, 1.0), 10.0, "a switch");
        set_str("50");
        assert_eq!(round(200.0, 100.0, 18.0, 1.0), 9.0);
        set_str("");
        assert_eq!(part(), 100);
    }
}
