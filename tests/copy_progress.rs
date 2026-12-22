//! Progress math used by the aethercopy window: speed sampling, smoothing, ETA and percentage.

use aether_rs::copy_dlg::{eta_secs, percent_done, sample_bps, smooth_speed};

#[test]
fn sample_bps_handles_zero_time() {
    assert_eq!(sample_bps(1000, 0.0), 0.0);
    assert_eq!(sample_bps(1000, -1.0), 0.0);
    assert_eq!(sample_bps(1000, 0.5), 2000.0);
}

#[test]
fn first_sample_is_taken_as_is() {
    assert_eq!(smooth_speed(0.0, 5_000_000.0), 5_000_000.0);
    assert_eq!(smooth_speed(1.0, 5_000_000.0), 5_000_000.0);
}

#[test]
fn smoothing_moves_toward_new_sample_without_jumping() {
    let mut speed = 100.0 * 1024.0 * 1024.0;
    // A single slow sample (a stall) must not drop the reading to near zero.
    speed = smooth_speed(speed, 1.0);
    assert!(speed > 60.0 * 1024.0 * 1024.0, "one stalled sample dropped speed to {speed}");
    // Repeated samples converge on the new value.
    for _ in 0..200 {
        speed = smooth_speed(speed, 1.0);
    }
    assert!(speed < 1.01, "speed did not settle: {speed}");
}

#[test]
fn eta_is_none_when_speed_is_unknown() {
    assert_eq!(eta_secs(10_000_000, 0.0), None);
    assert_eq!(eta_secs(10_000_000, 500.0), None);
    assert_eq!(eta_secs(0, 10_000_000.0), None);
}

#[test]
fn eta_rounds_up_to_whole_seconds() {
    assert_eq!(eta_secs(10_000, 4096.0), Some(3));
    assert_eq!(eta_secs(4096, 4096.0), Some(1));
    assert_eq!(eta_secs(200 << 20, (100 << 20) as f64), Some(2));
}

#[test]
fn percent_is_by_bytes_and_clamped() {
    assert_eq!(percent_done(0, 0), 100);
    assert_eq!(percent_done(0, 1000), 0);
    assert_eq!(percent_done(1, 3), 33);
    assert_eq!(percent_done(2000, 1000), 100);
    assert_eq!(percent_done(u64::MAX, u64::MAX), 100);
}
