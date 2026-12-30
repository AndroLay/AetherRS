//! The desktop icons as they are now, and their sizes. Main thread only.

use std::cell::{Ref, RefMut};
use std::collections::BTreeMap;
use std::time::Instant;
use windows::Win32::UI::Shell::ILFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;

/// One desktop icon. `pidl` is relative to the Desktop (so also absolute) and belongs to this icon.
pub(super) struct DeskIcon {
    pub(super) label: String,
    /// Parsing name: a file system path, or "::{CLSID}" for a virtual item.
    pub(super) path: String,
    pub(super) pidl: *mut ITEMIDLIST,
    pub(super) attrs: u32,
    /// A premultiplied 32 bpp bitmap as large as the icon; belongs to this icon.
    pub(super) bmp: HBITMAP,
    /// Size and time of the file when `bmp` was made; 0 = always read again (virtual items such as the bin).
    pub(super) stamp: u64,
    pub(super) selected: bool,
    pub(super) x: i32,
    pub(super) y: i32,
}

impl DeskIcon {
    pub(super) fn is_folder(&self) -> bool {
        self.attrs & SFGAO_FOLDER != 0 && self.attrs & SFGAO_STREAM == 0
    }
    pub(super) fn is_link(&self) -> bool {
        self.attrs & SFGAO_LINK != 0
    }
}

impl Drop for DeskIcon {
    fn drop(&mut self) {
        // SAFETY: pidl and bmp belong to this icon and aren't used after the drop.
        unsafe {
            if !self.pidl.is_null() {
                ILFree(Some(self.pidl));
            }
            if !self.bmp.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            }
        }
    }
}

/// Sizes that follow the DPI. Worked out again on every reload.
#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub(super) icon_px: i32,
    pub(super) cell_w: i32,
    pub(super) cell_h: i32,
    pub(super) line_h: i32,
    pub(super) margin: i32,
    pub(super) pad: i32,
    pub(super) font: HFONT,
    /// The shortcut arrow, as large as the icon (belongs to the module).
    pub(super) link: HICON,
}

/// Selection box: start point, current point (client coordinates), and the selection before it.
pub(super) struct Marquee {
    pub(super) start: POINT,
    pub(super) cur: POINT,
    pub(super) base: Vec<bool>,
}

/// The left button on an icon: for the drag threshold and a click without a drag.
pub(super) struct Press {
    pub(super) pt: POINT,
    pub(super) idx: usize,
    pub(super) mods: u32,
}

/// Renaming in place: the edit box and the item's pidl (a copy, freed at the end).
pub(super) struct Rename {
    pub(super) edit: HWND,
    pub(super) pidl: *mut ITEMIDLIST,
    pub(super) original: String,
}

pub(super) struct DeskState {
    pub(super) icons: Vec<DeskIcon>,
    pub(super) m: Option<Metrics>,
    pub(super) hover: i32,
    pub(super) focus: i32,
    pub(super) anchor: i32,
    pub(super) marquee: Option<Marquee>,
    pub(super) press: Option<Press>,
    pub(super) rename: Option<Rename>,
    pub(super) tracking_leave: bool,
    pub(super) notify_id: u32,
    /// After "New": an item made within 8 seconds goes straight into renaming.
    pub(super) pending_new: Option<Instant>,
    pub(super) rename_path: Option<String>,
    pub(super) ole_ok: Option<bool>,
    /// Saved free-position grid slots (`lower_path -> (col, row)`).
    pub(super) slots: BTreeMap<String, (i32, i32)>,
    pub(super) slots_loaded: bool,
    /// Active internal desktop-icon drag: `(start_client_pt, Vec<(lower_path, orig_col, orig_row)>)`.
    pub(super) internal_drag: Option<(POINT, Vec<(String, i32, i32)>)>,
}

static DESK_STATE: SyncCell<RefCell<DeskState>> = SyncCell::new(RefCell::new(DeskState {
    icons: Vec::new(),
    m: None,
    hover: -1,
    focus: -1,
    anchor: -1,
    marquee: None,
    press: None,
    rename: None,
    tracking_leave: false,
    notify_id: 0,
    pending_new: None,
    rename_path: None,
    ole_ok: None,
    slots: BTreeMap::new(),
    slots_loaded: false,
    internal_drag: None,
}));

/// Give it back before anything that can send a message; Windows may call back into the desktop.
pub(super) fn state() -> Ref<'static, DeskState> {
    DESK_STATE.borrow()
}

pub(super) fn state_mut() -> RefMut<'static, DeskState> {
    DESK_STATE.borrow_mut()
}

pub(super) fn desk_hwnd() -> HWND {
    DESK.get()
}

pub(super) fn scale(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

// SFGAO_* (Win32 values) as numbers, so that they don't depend on the binding's type.
pub(super) const SFGAO_LINK: u32 = 0x0001_0000;
pub(super) const SFGAO_STREAM: u32 = 0x0040_0000;
pub(super) const SFGAO_FOLDER: u32 = 0x2000_0000;
pub(super) const SFGAO_FILESYSTEM: u32 = 0x4000_0000;
