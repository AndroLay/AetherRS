//! The calendar flyout's plain logic. No Windows API; tests are in `tests/cal_logic.rs`.

/// One cell of the calendar grid. `in_month` is false for days of the month before or after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12Day {
    pub y: i32,
    pub m: i32,
    pub d: i32,
    pub in_month: bool,
}

const DAYS_IN_MONTH: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
/// Month offsets for Sakamoto's algorithm (index 0 = January).
const SAKAMOTO: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];

/// Gregorian leap year.
pub fn w12_is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Days in a month (1..12). A month outside that range gives 0.
pub fn w12_days_in_month(year: i32, month: i32) -> i32 {
    if !(1..=12).contains(&month) {
        return 0;
    }
    if month == 2 && w12_is_leap(year) {
        29
    } else {
        DAYS_IN_MONTH[(month - 1) as usize]
    }
}

/// Weekday of a Gregorian date (Sakamoto's algorithm): 0 = Sunday … 6 = Saturday. An `m` outside 1..12 uses offset 0
/// instead of panicking.
pub fn w12_day_of_week(y: i32, m: i32, d: i32) -> i32 {
    let y = if m < 3 { y - 1 } else { y };
    let t = usize::try_from(m - 1)
        .ok()
        .and_then(|i| SAKAMOTO.get(i))
        .copied()
        .unwrap_or(0);
    (y + y / 4 - y / 100 + y / 400 + t + d) % 7
}

/// Fills the 6x7 grid (42 cells) of a month (`year`, `month`). `first_dow` is like LOCALE_IFIRSTDAYOFWEEK: 0 = Monday
/// … 6 = Sunday. Cells outside the month hold the days before or after it, with `in_month` = false.
pub fn w12_month_grid(year: i32, month: i32, first_dow: i32, out: &mut [W12Day; 42]) {
    let first = w12_day_of_week(year, month, 1); // 0 = Sunday
    let start_sun = (first_dow + 1) % 7; // change to Sunday = 0
    let lead = (first - start_sun + 7) % 7; // cells before the 1st
    let dim = w12_days_in_month(year, month);

    let (mut py, mut pm) = (year, month - 1);
    if pm < 1 {
        pm = 12;
        py -= 1;
    }
    let prev_dim = w12_days_in_month(py, pm);

    let (mut ny, mut nm) = (year, month + 1);
    if nm > 12 {
        nm = 1;
        ny += 1;
    }

    for (i, cell) in out.iter_mut().enumerate() {
        let day = i as i32 - lead + 1;
        *cell = if day < 1 {
            W12Day { y: py, m: pm, d: prev_dim + day, in_month: false }
        } else if day <= dim {
            W12Day { y: year, m: month, d: day, in_month: true }
        } else {
            W12Day { y: ny, m: nm, d: day - dim, in_month: false }
        };
    }
}
