//! Clock logic: time formatting and timer countdown. No sound or window is used.

use super::*;

fn running_timer(secs: u64, base: u64) -> TimerItem {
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
    let base = 50_000u64;
    let mut t = running_timer(2, base);
    assert!(!t.tick(base + (1) * 1000));
    assert_eq!(t.rem_ms, 1000);
    assert!(t.tick(base + (3) * 1000));
    assert!(t.finished && !t.running && t.rem_ms == 0);
    // A finished timer must not fire again on later ticks.
    assert!(!t.tick(base + (4) * 1000));
}

#[test]
fn timer_finishes_after_long_gap_such_as_sleep() {
    // The wall-clock deadline has passed while the machine slept: it must end, not resume.
    let base = 50_000u64;
    let mut t = running_timer(600, base);
    assert!(t.tick(base + (11 * 3600) * 1000));
    assert_eq!(t.rem_ms, 0);
}

#[test]
fn paused_timer_does_not_move() {
    let base = 50_000u64;
    let mut t = running_timer(5, base);
    t.running = false;
    assert!(!t.tick(base + (10) * 1000));
    assert_eq!(t.rem_ms, 5000);
    assert!(!t.finished);
}

const DAY: u32 = 20261222;
const NEXT_DAY: u32 = 20261223;

#[test]
fn alarm_rings_once_at_its_minute() {
    assert!(alarm_due(450, Some(449), 450, 0, DAY));
    assert!(!alarm_due(450, Some(450), 450, DAY, DAY));
    assert!(!alarm_due(450, Some(450), 451, DAY, DAY));
}

#[test]
fn alarm_rings_when_a_check_skips_its_minute() {
    assert!(alarm_due(450, Some(449), 451, 0, DAY));
}

#[test]
fn alarm_does_not_ring_before_its_time_or_on_startup() {
    assert!(!alarm_due(450, Some(400), 401, 0, DAY));
    assert!(!alarm_due(450, None, 600, 0, DAY));
}

#[test]
fn alarm_in_a_dst_gap_rings_after_the_jump() {
    // Spring forward: 02:00 is followed by 03:00, so 02:30 never shows on the clock.
    assert!(alarm_due(150, Some(119), 180, 0, DAY));
}

#[test]
fn alarm_in_a_repeated_hour_rings_once() {
    // Fall back: 01:30 happens twice. The first pass sets last_fired, so the second does nothing.
    assert!(alarm_due(90, Some(89), 90, 0, DAY));
    assert!(!alarm_due(90, Some(120), 90, DAY, DAY));
}

#[test]
fn alarm_at_midnight_rings_on_the_next_day() {
    assert!(alarm_due(0, Some(1439), 0, DAY, NEXT_DAY));
    assert!(!alarm_due(0, Some(1439), 0, NEXT_DAY, NEXT_DAY));
}

#[test]
fn a_timer_can_get_more_time() {
    let mut t = running_timer(2, 0);
    assert!(t.tick(5_000));
    t.more(300);
    assert!(t.running && !t.finished && t.rem_ms == 300_000);
    t.more(60);
    assert_eq!((t.rem_ms, t.total_ms), (360_000, 360_000));
    t.reset();
    assert!(!t.running && t.rem_ms == t.total_ms);
}

#[test]
fn everything_survives_being_saved() {
    let timers = [TimerItem::new("Tea | green", 90)];
    let mut a = AlarmItem::new(6 * 60 + 45, 0b1_1111, "Work".into());
    a.enabled = false;
    let cities = first_cities();
    let (t, al, c) = read_state(&state_text(&timers, &[a], &cities)).unwrap();
    assert_eq!((t[0].name.as_str(), t[0].total_ms), ("Tea   green", 90_000));
    assert_eq!((al[0].hour, al[0].minute, al[0].days, al[0].enabled, al[0].label.as_str()), (6, 45, 0b1_1111, false, "Work"));
    assert_eq!(c, cities);
    // Everything deleted stays deleted.
    let (t, al, c) = read_state(&state_text(&[], &[], &[])).unwrap();
    assert!(t.is_empty() && al.is_empty() && c.is_empty());
}

#[test]
fn files_of_earlier_versions_are_read() {
    let (t, a, c) = read_state("F|25\nT|Pasta|600\nA|7|0|1|Good morning\n").unwrap();
    assert_eq!((t[0].total_ms, a[0].days, a[0].enabled, c.len()), (600_000, EVERY_DAY, true, 4));
    assert!(read_state("").is_none() && read_state("nonsense").is_none());
}
