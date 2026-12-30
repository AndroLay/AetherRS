//! What Alt+Tab and Task View have in common right now. Only this feature sees it.

use std::time::Instant;
use aether_shell_rt::prelude::*;
use crate::features::task_requests::VD_MAX;
use crate::tasks_logic::W12AltTab;
use super::cards::OvItem;

/// Timers of the hidden window.
pub(super) const TKT_SWSHOW: i32 = 1;
pub(super) const TKT_FOCUS: i32 = 2;
pub(super) const TKT_HUD: i32 = 3;
pub(super) const TKT_TVREBUILD: i32 = 4;
/// The most windows that are kept in mind for the virtual desktops.
pub(super) const VD_WINS: i32 = 256;
/// What is open (`Overlay::mode`).
pub(super) const OV_NONE: i32 = 0;
pub(super) const OV_SWITCH: i32 = 1;
pub const OV_TV: i32 = 2;

/// The highlight on its way from the old card to the new one (panel coordinates).
#[derive(Clone, Copy)]
pub(super) struct SwGlide {
    pub(super) from: RECT,
    pub(super) to: RECT,
    pub(super) t0: Instant,
}

/// Numbers, places and windows. The keyboard hook reads `alt_tab` from its own thread, so nothing that owns memory
/// belongs here: that is in `Lists`.
pub(super) struct Overlay {
    /// What is open: `OV_NONE`, `OV_SWITCH` (Alt+Tab) or `OV_TV` (Task View).
    pub(super) mode: Cell<i32>,
    pub(super) shown: Cell<bool>,
    /// The part of the screen (screen coordinates) covered by the overlay.
    pub(super) rc: Cell<RECT>,
    /// The windows: `ui` is drawn on and takes the input, `th` carries the live pictures, `bg` the wallpaper.
    pub(super) ui: Cell<HWND>,
    pub(super) th: Cell<HWND>,
    pub(super) bg: Cell<HWND>,
    pub(super) bg_thumb: Cell<isize>,

    // The cards.
    pub(super) sel: Cell<i32>,
    pub(super) hot: Cell<i32>,
    /// The mouse is on the close button of that card.
    pub(super) hot_x: Cell<bool>,
    /// The member of a snap group under the mouse, -1 = none.
    pub(super) hot_member: Cell<i32>,
    /// The mouse is being followed (`TrackMouseEvent`).
    pub(super) track: Cell<bool>,

    // Alt+Tab.
    /// What the keys mean at the moment.
    pub(super) alt_tab: Cell<W12AltTab>,
    pub(super) glide: Cell<Option<SwGlide>>,
    pub(super) fade_t0: Cell<Option<Instant>>,
    pub(super) alpha: Cell<u8>,
    /// Opening move of the panel (0 = just opening, 1 = in place); fade uses `alpha` only.
    pub(super) enter: Cell<f32>,
    /// Where the reel styles stand between the cards, and their way to the next one (from, to, start).
    pub(super) pos: Cell<f32>,
    pub(super) roll: Cell<Option<(f32, f32, Instant)>>,

    // Task View.
    /// The desktop cards; the one behind the last desktop is "New desktop".
    pub(super) desks: RefCell<[RECT; VD_MAX as usize + 1]>,
    pub(super) desk_thumbs: RefCell<[isize; VD_MAX as usize]>,
    pub(super) desk_hot: Cell<i32>,
    pub(super) desk_hot_x: Cell<bool>,
    /// The desktop whose name is being written, -1 = none.
    pub(super) rename_desk: Cell<i32>,
    /// A window card being dragged to a desktop, -1 = none.
    pub(super) drag_item: Cell<i32>,
    pub(super) drag_on: Cell<bool>,
    pub(super) drag_from: Cell<POINT>,
    pub(super) drag_at: Cell<POINT>,
    /// Animation: 0 = idle, 1 = entering, 2 = exiting.
    pub(super) phase: Cell<u8>,
    pub(super) anim_t0: Cell<Option<Instant>>,
    pub(super) anim_from: Cell<f32>,
    pub(super) anim_p: Cell<f32>,
    /// The window to go to once Task View has closed.
    pub(super) close_to: Cell<Option<HWND>>,
    /// The slide to another desktop.
    pub(super) slide_t0: Cell<Option<Instant>>,
    pub(super) slide_dir: Cell<i32>,
}

/// What owns memory; only for the thread of the windows.
pub(super) struct Lists {
    pub(super) items: RefCell<Vec<OvItem>>,
    /// Single windows whose card shows a whole program or snap group.
    pub(super) members: RefCell<Vec<OvItem>>,
    pub(super) rename_text: RefCell<String>,
}

const NO_WND: HWND = HWND(std::ptr::null_mut());
const NO_RC: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };

static OV: SyncCell<Overlay> = SyncCell::new(Overlay {
    mode: Cell::new(OV_NONE),
    shown: Cell::new(false),
    rc: Cell::new(NO_RC),
    ui: Cell::new(NO_WND),
    th: Cell::new(NO_WND),
    bg: Cell::new(NO_WND),
    bg_thumb: Cell::new(0),
    sel: Cell::new(-1),
    hot: Cell::new(-1),
    hot_x: Cell::new(false),
    hot_member: Cell::new(-1),
    track: Cell::new(false),
    alt_tab: Cell::new(W12AltTab { state: 0, alt_vk: 0 }),
    glide: Cell::new(None),
    fade_t0: Cell::new(None),
    alpha: Cell::new(255),
    enter: Cell::new(1.0),
    pos: Cell::new(0.0),
    roll: Cell::new(None),
    desks: RefCell::new([NO_RC; VD_MAX as usize + 1]),
    desk_thumbs: RefCell::new([0; VD_MAX as usize]),
    desk_hot: Cell::new(-1),
    desk_hot_x: Cell::new(false),
    rename_desk: Cell::new(-1),
    drag_item: Cell::new(-1),
    drag_on: Cell::new(false),
    drag_from: Cell::new(POINT { x: 0, y: 0 }),
    drag_at: Cell::new(POINT { x: 0, y: 0 }),
    phase: Cell::new(0),
    anim_t0: Cell::new(None),
    anim_from: Cell::new(0.0),
    anim_p: Cell::new(1.0),
    close_to: Cell::new(None),
    slide_t0: Cell::new(None),
    slide_dir: Cell::new(0),
});

static LISTS: SyncCell<Lists> = SyncCell::new(Lists {
    items: RefCell::new(Vec::new()),
    members: RefCell::new(Vec::new()),
    rename_text: RefCell::new(String::new()),
});

#[inline]
pub(super) fn ov() -> &'static Overlay {
    &OV
}

#[inline]
pub(super) fn lists() -> &'static Lists {
    &LISTS
}
