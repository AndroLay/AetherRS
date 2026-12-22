//! Calendar month grid and today marker, as pure functions (no window, no locale call).
//! Covers 4, 5 and 6 week months, the first weekday (0 = Monday, 6 = Sunday, as
//! LOCALE_IFIRSTDAYOFWEEK), leap years, the year change and the marker after midnight.
//! Run with `cargo test --test calendar_layout`.
use aether_rs::cal_logic::{w12_days_in_month, w12_month_grid, W12Day};
use aether_rs::shell::calendar::cal_is_today;

const MON_FIRST: i32 = 0;
const SUN_FIRST: i32 = 6;

/// Number of week rows a month needs: the grid has 6 rows, unused trailing rows are all out of month.
fn rows_used(year: i32, month: i32, first_dow: i32) -> usize {
    let mut g = [W12Day::default(); 42];
    w12_month_grid(year, month, first_dow, &mut g);
    let last_in = g.iter().rposition(|d| d.in_month).expect("month has days");
    last_in / 7 + 1
}

/// Index of the first in-month cell.
fn first_in_month(g: &[W12Day; 42]) -> usize {
    g.iter().position(|d| d.in_month).expect("month has days")
}

#[test]
fn four_week_month_fits_in_four_rows() {
    // Feb 2027 starts on a Monday and has 28 days: exactly four full weeks (Monday first).
    assert_eq!(rows_used(2027, 2, MON_FIRST), 4);
    let mut g = [W12Day::default(); 42];
    w12_month_grid(2027, 2, MON_FIRST, &mut g);
    assert_eq!(first_in_month(&g), 0);
    assert!(g[27].in_month && g[27].d == 28 && !g[28].in_month);
}

#[test]
fn five_week_month() {
    // Mar 2026 starts on a Sunday and has 31 days: five rows with Sunday first.
    assert_eq!(rows_used(2026, 3, SUN_FIRST), 5);
    // Same month with Monday first starts one cell later and needs six rows.
    assert_eq!(rows_used(2026, 3, MON_FIRST), 6);
}

#[test]
fn six_week_month() {
    // Nov 2026 starts on a Sunday; Monday first pushes it to six rows.
    assert_eq!(rows_used(2026, 11, MON_FIRST), 6);
    // Aug 2026 starts on a Saturday with 31 days: a Sunday-first week leaves six rows.
    assert_eq!(rows_used(2026, 8, SUN_FIRST), 6);
}

#[test]
fn first_weekday_follows_locale_value() {
    // Nov 2026 (1 Nov = Sunday): Monday first puts the 1st in column 6, Sunday first in column 0.
    let mut mon = [W12Day::default(); 42];
    let mut sun = [W12Day::default(); 42];
    w12_month_grid(2026, 11, MON_FIRST, &mut mon);
    w12_month_grid(2026, 11, SUN_FIRST, &mut sun);
    assert_eq!(first_in_month(&mon), 6);
    assert_eq!(first_in_month(&sun), 0);
    // The first column always holds the locale's first day: a Monday in one, a Sunday in the other.
    assert_eq!(mon[0].d, 26); // Monday 26 Oct 2026
    assert_eq!(sun[0].d, 1); // Sunday 1 Nov 2026
    // Every row begins on the first weekday; the cells in a row are consecutive dates.
    for row in 0..6 {
        for col in 1..7 {
            let (a, b) = (mon[row * 7 + col - 1], mon[row * 7 + col]);
            assert!(b.d == a.d + 1 || b.d == 1, "consecutive dates in row {row}");
        }
    }
}

#[test]
fn leap_years() {
    assert_eq!(w12_days_in_month(2028, 2), 29);
    assert_eq!(w12_days_in_month(2000, 2), 29);
    assert_eq!(w12_days_in_month(2027, 2), 28);
    assert_eq!(w12_days_in_month(2100, 2), 28);
    // Feb 2028 starts on a Tuesday: 29 days need five rows with Monday first.
    assert_eq!(rows_used(2028, 2, MON_FIRST), 5);
    let mut g = [W12Day::default(); 42];
    w12_month_grid(2028, 2, MON_FIRST, &mut g);
    let last = g.iter().rev().find(|d| d.in_month).unwrap();
    assert!(last.m == 2 && last.d == 29);
}

#[test]
fn year_change_fills_from_previous_and_next_year() {
    // Jan 2027 begins Monday-first on Monday 28 Dec 2026 (four lead-in days).
    let mut g = [W12Day::default(); 42];
    w12_month_grid(2027, 1, MON_FIRST, &mut g);
    assert!(g[0].y == 2026 && g[0].m == 12 && g[0].d == 28 && !g[0].in_month);
    assert!(g[4].y == 2027 && g[4].m == 1 && g[4].d == 1 && g[4].in_month);
    // Dec 2026 trailing cells roll into January 2027 without a gap.
    w12_month_grid(2026, 12, MON_FIRST, &mut g);
    let trail = g.iter().rev().find(|d| d.m == 1).expect("trailing January cells");
    assert!(trail.y == 2027 && trail.m == 1);
}

#[test]
fn today_marker_only_on_in_month_cell() {
    let mut g = [W12Day::default(); 42];
    w12_month_grid(2026, 12, MON_FIRST, &mut g);
    let today = (2026, 12, 23);
    let hits = g.iter().filter(|d| cal_is_today(d, today)).count();
    assert_eq!(hits, 1);
    // A leading cell from November with the same day number is not today.
    let nov = W12Day { y: 2026, m: 11, d: 23, in_month: false };
    assert!(!cal_is_today(&nov, today));
}

#[test]
fn today_marker_moves_after_midnight() {
    // Panel open on 31 Dec 2026; at midnight the marker must move to 1 Jan 2027 on the next draw.
    let mut dec = [W12Day::default(); 42];
    w12_month_grid(2026, 12, MON_FIRST, &mut dec);
    let mut jan = [W12Day::default(); 42];
    w12_month_grid(2027, 1, MON_FIRST, &mut jan);

    let dec31 = dec.iter().find(|d| d.in_month && d.d == 31).unwrap();
    let jan1 = jan.iter().find(|d| d.in_month && d.d == 1).unwrap();
    assert!(cal_is_today(dec31, (2026, 12, 31)));
    assert!(!cal_is_today(dec31, (2027, 1, 1)));
    assert!(cal_is_today(jan1, (2027, 1, 1)));
    // Dec 31 can appear as a leading cell of the January grid; it never gets the marker.
    assert!(!cal_is_today(&W12Day { y: 2026, m: 12, d: 31, in_month: false }, (2027, 1, 1)));
}
