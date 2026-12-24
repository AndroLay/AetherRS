//! Tests of `w12_month_grid` and `w12_days_in_month`.
use aether_rs::cal_logic::{w12_days_in_month, w12_month_grid, W12Day};

// Tests of the calendar flyout's logic.
#[test]
fn month_grid_works() {
    let mut g = [W12Day::default(); 42];
    // Monday is the first day: 1 Nov 2026 is a Sunday (index 6); 12 Nov 2026 is a Thursday.
    w12_month_grid(2026, 11, 0, &mut g);
    assert!(g[0].y == 2026 && g[0].m == 10 && g[0].d == 26 && !g[0].in_month);
    assert!(g[6].m == 11 && g[6].d == 1 && g[6].in_month && g[17].d == 12);
    // Sunday is the first day: 1 Nov 2026 is at index 0.
    w12_month_grid(2026, 11, 6, &mut g);
    assert!(g[0].m == 11 && g[0].d == 1);
    // February 2026 (1 Feb = Sunday, 28 days) ends on 28 Feb and goes on into March.
    w12_month_grid(2026, 2, 0, &mut g);
    assert!(g[6].d == 1 && g[33].d == 28 && g[34].m == 3 && g[41].d == 8);
    assert!(w12_days_in_month(2028, 2) == 29);
    assert!(w12_days_in_month(2100, 2) == 28);
    assert!(w12_days_in_month(2000, 2) == 29);
    // Across the year: January 2026 starts with 29 Dec 2025.
    w12_month_grid(2026, 1, 0, &mut g);
    assert!(g[0].y == 2025 && g[0].m == 12 && g[0].d == 29);
}
