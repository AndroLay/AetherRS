//! Points inside window messages: signed, since a screen can lie left of or above the first one.

use windows::Win32::Foundation::LPARAM;

/// `MAKELPARAM(x, y)` for messages with signed coordinates.
pub(crate) fn make_lparam(x: i32, y: i32) -> LPARAM {
    LPARAM((((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF)) as isize)
}

// GET_X_LPARAM / GET_Y_LPARAM: the crate doesn't have these macros.
pub(crate) fn lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as u16 as i16 as i32
}

pub(crate) fn lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}
