//! What is going on right now: which program is in front, full screen, whether AetherRS is the shell, where its folder is.

use std::sync::atomic::AtomicI32;
use crate::prelude::*;

pub static WM_SHELLHOOK: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static WM_TASKBARCREATED: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
/// The registered message "AetherRS.SettingsChanged" from aethersettings.exe: read settings.ini again.
pub static WM_AETHER_SETTINGS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static DIR: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static INI: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static APPS_TXT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static WIN_KEY: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(true);
// The full-screen window in front: 0 = none, 1 = video (browser/player), 2 = game or anything else.
pub static FS_KIND: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
pub static SHELL_MODE: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub(super) static EXPLORER_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Explorer runs as the hidden shell (it hosts Store apps): AppBar messages go to Explorer, stopHosts pauses.
pub fn explorer_up() -> bool {
    EXPLORER_UP.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_explorer_up(up: bool) {
    EXPLORER_UP.store(up, std::sync::atomic::Ordering::Relaxed);
}

pub static ORIG_AUTO_HIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static FULLSCREEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Game mode: the front window is full screen. Written by the UI thread (`update_foreground`), read by the keyboard
/// hook's thread.
pub static GAME_FS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `[shell] gamehook` (only read): 1 = the hook stays during full screen but does very little, 0 = the hook is
/// removed during full screen (only outside shell mode; shell mode needs it for Alt+Tab and the Win key).
pub static GAME_HOOK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static FG_VALID: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static QUITTING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub static AB_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static FULLSCREEN_START_PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static QUIET: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub static FG_RECT: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));

pub static USB_COUNT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static DESK_Z_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
// ---- Taskbar, tray, flyout, animation ----
pub static TRAY_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static TRAY_PID: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
// The rest of the tray is in aether-shell/src/features/tray.
pub static DESK: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static RAD_WIFI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// Used across threads, so an AtomicI32 and not a SyncCell.
pub static RAD_BUSY: AtomicI32 = AtomicI32::new(0);
pub static RAD_PEND_KIND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static RAD_PEND_ON: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static EXPLORER_ON_EXIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static WIN_KEY_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
