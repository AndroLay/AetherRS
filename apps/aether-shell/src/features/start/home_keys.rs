//! The arrow keys between pinned and recent programs.

use aether_shell_rt::drawing::stroke_rr;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::sf;
use super::state::START;

const HOME_PIN_COLS: i32 = 6;
const HOME_REC_COLS: i32 = 2;
pub(super) const HOME_REC_MAX: i32 = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HomeDir {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

pub(super) fn home_nav(cur: i32, pins: i32, recs: i32, dir: HomeDir) -> i32 {
    let total = pins + recs;
    if total <= 0 {
        return -1;
    }
    match dir {
        HomeDir::First => return 0,
        HomeDir::Last => return total - 1,
        _ => {}
    }
    if cur < 0 || cur >= total {
        return 0;
    }
    if cur < pins {
        let row = cur / HOME_PIN_COLS;
        let col = cur % HOME_PIN_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_PIN_COLS - 1 && cur + 1 < pins { cur + 1 } else { cur },
            HomeDir::Up => if row > 0 { cur - HOME_PIN_COLS } else { cur },
            HomeDir::Down => {
                let below = cur + HOME_PIN_COLS;
                if below < pins {
                    below
                } else if (row + 1) * HOME_PIN_COLS < pins {
                    pins - 1
                } else if recs > 0 {
                    pins
                } else {
                    cur
                }
            }
            _ => cur,
        }
    } else {
        let k = cur - pins;
        let row = k / HOME_REC_COLS;
        let col = k % HOME_REC_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_REC_COLS - 1 && cur + 1 < total { cur + 1 } else { cur },
            HomeDir::Up => {
                if row > 0 {
                    cur - HOME_REC_COLS
                } else if pins > 0 {
                    let start = ((pins - 1) / HOME_PIN_COLS) * HOME_PIN_COLS;
                    (start + col).min(pins - 1)
                } else {
                    cur
                }
            }
            HomeDir::Down => if cur + HOME_REC_COLS < total { cur + HOME_REC_COLS } else { cur },
            _ => cur,
        }
    }
}

pub(super) fn home_app_at(sel: i32) -> Option<i32> {
    let pins = START.lists.pinned.borrow();
    if sel < 0 {
        return None;
    }
    if (sel as usize) < pins.len() {
        return Some(pins[sel as usize]);
    }
    let recs = START.lists.recent.borrow();
    let k = sel as usize - pins.len();
    recs.iter().take(HOME_REC_MAX as usize).nth(k).copied()
}

pub(super) fn home_focus_ring(x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F) {
    stroke_rr(x0 + sf(1.0), y0 + sf(1.0), x1 - sf(1.0), y1 - sf(1.0), sf(10.0), c, 0.9, sf(1.5));
}

#[cfg(test)]
mod home_nav_tests {
    use super::{home_nav, HomeDir};

    #[test]
    fn empty_home_has_no_focus() {
        assert_eq!(home_nav(-1, 0, 0, HomeDir::Down), -1);
    }

    #[test]
    fn first_arrow_focuses_first_item() {
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Down), 0);
        assert_eq!(home_nav(-1, 0, 3, HomeDir::Right), 0);
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Last), 10);
    }

    #[test]
    fn pinned_grid_moves_within_rows() {
        assert_eq!(home_nav(5, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Left), 6);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Left), 0);
        assert_eq!(home_nav(4, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Up), 1);
    }

    #[test]
    fn down_into_partial_last_row_lands_on_last_pin() {
        assert_eq!(home_nav(4, 8, 0, HomeDir::Down), 7);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn down_from_last_pin_row_goes_to_recent() {
        assert_eq!(home_nav(6, 8, 3, HomeDir::Down), 8);
        assert_eq!(home_nav(3, 6, 3, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn recent_list_two_columns_and_partial_row() {
        assert_eq!(home_nav(8, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Left), 8);
        assert_eq!(home_nav(8, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Right), 10);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Up), 7);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Up), 8);
    }

    #[test]
    fn recent_up_without_pins_stays() {
        assert_eq!(home_nav(0, 0, 3, HomeDir::Up), 0);
        assert_eq!(home_nav(2, 0, 3, HomeDir::Down), 2);
    }

    #[test]
    fn home_and_end_and_out_of_range() {
        assert_eq!(home_nav(7, 8, 3, HomeDir::First), 0);
        assert_eq!(home_nav(0, 8, 3, HomeDir::Last), 10);
        assert_eq!(home_nav(99, 8, 3, HomeDir::Down), 0);
    }
}
