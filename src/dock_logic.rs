//! What Win+1..9 does on the taskbar. Plain logic without Win32; tests are in `tests/dock_logic.rs`.

/// `w12_dock_pick`: no window, start the program.
pub const W12DK_LAUNCH: i32 = -1;
/// `w12_dock_pick`: the only window is active already, minimize it.
pub const W12DK_MINIMIZE: i32 = -2;

/// `nw`: number of the program's windows; `cur`: index of the active one, -1 when it is none of them. Gives the index
/// of the window to activate; `W12DK_LAUNCH` without windows; `W12DK_MINIMIZE` when the only window is active
/// already.
pub fn w12_dock_pick(nw: i32, cur: i32) -> i32 {
    if nw <= 0 {
        return W12DK_LAUNCH;
    }
    if cur < 0 || cur >= nw {
        return 0;
    }
    if nw == 1 {
        return W12DK_MINIMIZE;
    }
    (cur + 1) % nw
}
