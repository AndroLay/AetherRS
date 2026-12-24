//! One way to set a time everywhere in Clock: hours, minutes, and seconds as cells. Digits are typed into the chosen cell
//! and move on to the next one; the arrows and the mouse wheel count up and down.

/// What the cells of a field stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A length up to 99:59:59.
    Length,
    /// A time of day, without seconds.
    Clock,
}

impl Kind {
    pub fn cells(self) -> usize {
        match self {
            Kind::Length => 3,
            Kind::Clock => 2,
        }
    }
    fn top(self, cell: usize) -> u32 {
        match (self, cell) {
            (Kind::Length, 0) => 99,
            (Kind::Clock, 0) => 23,
            _ => 59,
        }
    }
}

const UNIT: [u32; 3] = [3600, 60, 1];

pub fn split(secs: u32) -> [u32; 3] {
    [secs / 3600, secs / 60 % 60, secs % 60]
}

/// A digit typed into a cell; `first` = the first one since the cell was chosen. Returns the new time and whether the cell
/// is full, so that the next one comes.
pub fn typed(kind: Kind, secs: u32, cell: usize, digit: u32, first: bool) -> (u32, bool) {
    let mut v = split(secs);
    let top = kind.top(cell);
    let both = v[cell] * 10 + digit;
    let second = !first && both <= top;
    v[cell] = if second { both } else { digit };
    // "7" in a cell that ends at 59 can't become a longer number.
    let full = second || digit * 10 > top;
    (v[0] * 3600 + v[1] * 60 + v[2], full)
}

/// Backspace: the last digit of the cell goes.
pub fn erased(secs: u32, cell: usize) -> u32 {
    let v = split(secs)[cell];
    secs - (v - v / 10) * UNIT[cell]
}

/// One more or less in a cell. Minutes carry over into the hours; a time of day begins anew at midnight.
pub fn stepped(kind: Kind, secs: u32, cell: usize, by: i32) -> u32 {
    let to = i64::from(secs) + i64::from(by) * i64::from(UNIT[cell]);
    match kind {
        Kind::Clock => to.rem_euclid(86_400) as u32,
        Kind::Length => to.clamp(0, 99 * 3600 + 3599) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_fills_one_cell_after_the_other() {
        // 0 1 2 5 3 0 = 1 h 25 min 30 s
        let (mut t, mut cell, mut first) = (0, 0, true);
        for d in [0, 1, 2, 5, 3, 0] {
            let (new, full) = typed(Kind::Length, t, cell, d, first);
            (t, first) = (new, full);
            cell += usize::from(full);
        }
        assert_eq!((t, cell), (3600 + 25 * 60 + 30, 3));
        // A 7 for minutes is whole at once, and what was there before is replaced.
        assert_eq!(typed(Kind::Length, 45 * 60, 1, 7, true), (7 * 60, true));
        assert_eq!(typed(Kind::Clock, 0, 0, 2, true), (2 * 3600, false));
        // 2 then 9 is no hour of a day: the 9 counts.
        assert_eq!(typed(Kind::Clock, 2 * 3600, 0, 9, false), (9 * 3600, true));
    }

    #[test]
    fn arrows_carry_over() {
        assert_eq!(stepped(Kind::Length, 59 * 60 + 59, 2, 1), 3600);
        assert_eq!(stepped(Kind::Length, 0, 1, -1), 0);
        assert_eq!(stepped(Kind::Clock, 0, 1, -1), 86_340);
        assert_eq!(stepped(Kind::Clock, 23 * 3600, 0, 1), 0);
        assert_eq!(erased(3600 + 25 * 60, 1), 3600 + 2 * 60);
    }
}
