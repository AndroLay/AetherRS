//! Clock logic: time formatting and timer countdown. No sound or window is used.

use super::*;

fn running_timer(secs: u64, base: Instant) -> TimerItem {
    let mut t = TimerItem::new("test", secs);
    t.running = true;
    t.last_tick = Some(base);
    t
}

#[test]
fn countdown_rounds_up_to_whole_seconds() {
    assert_eq!(fmt_hms(0), "00:00");
    assert_eq!(fmt_hms(1), "00:01");
    assert_eq!(fmt_hms(59_000), "00:59");
    assert_eq!(fmt_hms(60_000), "01:00");
    assert_eq!(fmt_hms(3_599_001), "01:00:00");
    assert_eq!(fmt_hms(3_600_000), "01:00:00");
}

#[test]
fn stopwatch_format() {
    assert_eq!(fmt_sw(Duration::ZERO), "00:00:00.00");
    assert_eq!(fmt_sw(Duration::from_millis(3_723_456)), "01:02:03.45");
    assert_eq!(fmt_sw(Duration::from_millis(59_999)), "00:00:59.99");
}

#[test]
fn timer_counts_down_and_finishes_once() {
    let base = Instant::now();
    let mut t = running_timer(2, base);
    assert!(!t.tick(base + Duration::from_secs(1)));
    assert_eq!(t.rem_ms, 1000);
    assert!(t.tick(base + Duration::from_secs(3)));
    assert!(t.finished && !t.running && t.rem_ms == 0);
    // A finished timer must not fire again on later ticks.
    assert!(!t.tick(base + Duration::from_secs(4)));
}

#[test]
fn timer_finishes_after_long_gap_such_as_sleep() {
    // The wall-clock deadline has passed while the machine slept: it must end, not resume.
    let base = Instant::now();
    let mut t = running_timer(600, base);
    assert!(t.tick(base + Duration::from_secs(11 * 3600)));
    assert_eq!(t.rem_ms, 0);
}

#[test]
fn paused_timer_does_not_move() {
    let base = Instant::now();
    let mut t = running_timer(5, base);
    t.running = false;
    assert!(!t.tick(base + Duration::from_secs(10)));
    assert_eq!(t.rem_ms, 5000);
    assert!(!t.finished);
}
