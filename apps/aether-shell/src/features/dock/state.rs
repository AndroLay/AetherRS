//! What more than one part of the dock needs: the icon being dragged, bouncing or flying, and the enlarged one.

use aether_shell_rt::bar::MAXPILLS;
use aether_shell_rt::prelude::*;

pub const PILL_PAD: i32 = 4;
/// Windows of one program with a place of their own on the taskbar (their menu has room for 100).
pub const MAXW: i32 = 64;
pub const NOTE_T1: &str = "Create new note";
pub const NOTE_T2: &str = "Notepad";

pub static TRACKING: SyncCell<Cell<[bool; MAXPILLS as usize]>> =
    SyncCell::new(Cell::new([false; MAXPILLS as usize]));

pub static DOCK_HX: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static DOCK_HPILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DOCK_MAG_X: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static DOCK_MAG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static DRAG_CAND: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static DRAG_ITEM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static SETTLE_APP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static SETTLE_K: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
pub static ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BOUNCE_KEY: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static BOUNCE_START: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

pub static ANIM_FROM: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));

pub static ANIM_TO: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));

pub static ANIM_START: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
