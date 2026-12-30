//! What other parts can ask Alt+Tab, Task View and the virtual desktops to do: a `WM_W12_TASK` message to `TK_MSG`. It knows
//! nothing of those who ask, nor of the switcher, so both can use it.

use aether_shell_rt::prelude::*;

/// The hidden window that takes the requests.
pub static TK_MSG: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// The most virtual desktops.
pub const VD_MAX: i32 = 9;

pub const TK_SW_STEP: i32 = 1;
pub const TK_SW_COMMIT: i32 = 2;
pub const TK_SW_CANCEL: i32 = 3;
pub const TK_TASKVIEW: i32 = 4;
pub const TK_DESK_GO: i32 = 5;
pub const TK_DESK_NEW: i32 = 6;
pub const TK_DESK_CLOSE: i32 = 7;
pub const TK_MOVE_WIN: i32 = 8;
pub const TK_GEST_UP: i32 = 9;
pub const TK_GEST_DOWN: i32 = 10;
pub const TK_VD_MOVE_TO: i32 = 11;
