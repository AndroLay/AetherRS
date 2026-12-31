//! The bar as data: its items, the windows it is made of (pills), and the panels it opens.

use crate::drawing::MEMDC;
use crate::prelude::*;

// ---- Layout, mode, network ----
pub const BAR_H: i32 = 48;
/// Segmented taskbar height.
pub const BAR_H_SEG: i32 = 54;
pub const BAR_H_SMALL: i32 = 38;
pub const ICON_PX: i32 = 26;
pub const ICON_PX_SM: i32 = 22;
pub const SLOT: i32 = 44;
pub const SLOT_SMALL: i32 = 36;
pub const TRAY_SLOT: i32 = 30;
pub const TRAY_SLOT_SMALL: i32 = 26;
pub const GAP: i32 = 6;
pub const MARGIN_B: i32 = 8;
pub const RESERVE_GAP: i32 = 4;
pub const MODE_SEGMENTED: i32 = 0;
pub const MODE_DOCK: i32 = 1;
pub const MODE_CLASSIC: i32 = 2;
/// A slim bar at the top with Start and the tray, and a dock with the apps at the bottom.
pub const MODE_SPLIT: i32 = 3;
/// Programs on the taskbar and pinned to Start.
pub const MAXAPPS: i32 = 96;
// ---- Pills and dock items ----
pub const IT_NOTE: i32 = 0;
pub const IT_APP: i32 = 1;
pub const IT_SEARCH: i32 = 2;
pub const IT_START: i32 = 3;
pub const IT_TASKVIEW: i32 = 4;
pub const IT_NET: i32 = 5;
pub const IT_VOL: i32 = 6;
pub const IT_BAT: i32 = 7;
pub const IT_TCLOCK: i32 = 8;
pub const IT_CHEV: i32 = 9;
pub const IT_BELL: i32 = 10;
pub const IT_CLOCK: i32 = 11;
pub const IT_MEDIA_MAIN: i32 = 12;
pub const IT_MEDIA_PREV: i32 = 13;
pub const IT_MEDIA_PLAY: i32 = 14;
pub const IT_MEDIA_NEXT: i32 = 15;
pub const IT_USB: i32 = 16;
/// Processor and memory use, and the weather, on the taskbar.
pub const IT_STAT: i32 = 17;
pub const IT_WEATHER: i32 = 18;
/// Free room and a thin line between two parts; `Item::app` = its place in `BAR_ORDER`.
pub const IT_GAP: i32 = 19;
pub const IT_LINE: i32 = 20;
pub const IT_SPEED: i32 = 21;
pub const IT_TIMER: i32 = 22;
pub const IT_EVENT: i32 = 23;
pub const IT_MUSIC: i32 = 24;
pub const IT_BIN: i32 = 25;
pub const IT_DESKTOP: i32 = 26;
/// The name of the app in front.
pub const IT_TITLE: i32 = 27;
/// Taskbar printer queue/status tray icon (appears when printing or when a printer needs attention).
pub const IT_PRINTER: i32 = 28;
pub const IT_KBD: i32 = 29;
/// The virtual desktops.
pub const IT_DESKS: i32 = 30;
pub const MAXITEMS: i32 = 144;
pub const NBOTTOM: i32 = 6;
pub const P_SYS: i32 = 6;
pub const P_CAL: i32 = 7;
pub const P_CLOCK: i32 = 8;
pub const P_MEDIA: i32 = 9;
/// First dynamic desktop widget pill slot (slots `P_WG_EXT..MAXPILLS` host additional built-in and SDK widgets).
pub const P_WG_EXT: i32 = 10;
/// Total simultaneous desktop widget slots: `P_SYS` (0), `P_CAL` (1), and `P_WG_EXT..MAXPILLS` (2..10).
pub const MAX_WIDGET_SLOTS: usize = 64;
pub const MAXPILLS: i32 = P_WG_EXT + (MAX_WIDGET_SLOTS as i32 - 2);
pub const P_TOP: i32 = P_SYS;
pub const PN_START: i32 = 0;
pub const PN_QS: i32 = 1;
pub const PN_WIFI: i32 = 2;
pub const PN_BATT: i32 = 3;
pub const PN_CAL: i32 = 4;
// ---- Other constants ----
pub const NOTE_APP: &str = "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
// ---- Pills, dragging, glass, glow ----
pub static NITEMS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static HOT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static POP_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PANEL_OPEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DOCK_MAG_GAIN: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
pub static GLOW: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static WG_SCALE: SyncCell<Cell<[f32; MAX_WIDGET_SLOTS]>> = SyncCell::new(Cell::new([1.0; MAX_WIDGET_SLOTS]));
pub static WG_HOVER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static GLOW_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static FLY: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static ANIM_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static WG_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static PAN: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub const G_NOTE: i32 = 0;
pub const G_LEFT: i32 = 1;
pub const G_RUN: i32 = 4;
pub const G_TRAY: i32 = 5;
pub const G_COUNT: i32 = 6;
/// Things on the second taskbar, and its window.
pub const G_SECOND: i32 = 6;
/// The left end of the upper bar in "Top bar and dock", and of the classic bar.
pub const G_TITLE: i32 = 7;
/// The middle of the upper bar.
pub const G_MIDDLE: i32 = 8;

/// Length of the weather with words.
pub const WEATHER_WORDS: f32 = 164.0;

pub const P_SECOND: i32 = 3;

#[derive(Clone, Copy)]
pub struct PanHitRec {
    pub r: D2D_RECT_F,
    pub id: i32,
}

/// `ty`, because `type` is a Rust keyword.
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub ty: i32,
    pub app: i32,
    pub group: i32,
    pub pill: i32,
    pub x: f32,
    pub w: f32,
    pub hov: f32,
    pub dx: f32,
    pub act: f32,
}

/// What the wallpaper behind a widget is like, that is, which text it needs.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Ground {
    #[default]
    Unknown,
    /// Light text.
    Dark,
    /// Dark text.
    Bright,
}

#[derive(Clone, Copy, Default)]
pub struct Pill {
    pub h: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub ht: i32,
    pub want: bool,
    pub shown: bool,
    pub topped: bool,
    /// A widget that nobody can see, because windows lie over it.
    pub covered: bool,
    /// A widget without a card: what the wallpaper behind it is like.
    pub ground: Ground,
    pub applied: RECT,
}

/// Has `MAXITEMS` entries after `items_ensure()`; `NITEMS` says how many are in use.
pub static ITEMS: SyncCell<RefCell<Vec<Item>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Has `MAXPILLS` entries after `pills_ensure()`.
pub static PILLS: SyncCell<RefCell<Vec<Pill>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Widget pill index currently under drag or highlight (`-1` = none).
pub static WG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Ensures `ITEMS` has `MAXITEMS` entries; calling it again is a no-op.
pub fn items_ensure() {
    let mut v = ITEMS.borrow_mut();
    if v.len() < MAXITEMS as usize {
        v.resize(MAXITEMS as usize, Item::default());
    }
}

/// Ensures `PILLS` has `MAXPILLS` entries; calling it again is a no-op.
pub fn pills_ensure() {
    let mut v = PILLS.borrow_mut();
    if v.len() < MAXPILLS as usize {
        v.resize(MAXPILLS as usize, Pill::default());
    }
}

/// Can one of these items be seen right now on a bar at the upper edge of this screen? A bar that is hidden or may lie
/// under windows doesn't count.
pub fn seen_on_top(mon: &RECT, types: &[i32]) -> bool {
    let low = mon.top + (mon.bottom - mon.top) / 4;
    let up_there = |pill: i32| {
        PILLS.borrow().get(pill as usize).is_some_and(|p| {
            let r = p.applied;
            p.shown && p.topped && r.top >= mon.top && r.bottom <= low && r.left >= mon.left && r.right <= mon.right
        })
    };
    ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).any(|i| types.contains(&i.ty) && up_there(i.pill))
}

/// Presents `MEMDC` onto layered window `h` at screen rect `wr` with overall `alpha`.
pub fn layer_present(h: HWND, wr: &RECT, alpha: u8) {
    let src = POINT { x: 0, y: 0 };
    let dst = POINT { x: wr.left, y: wr.top };
    let sz = SIZE {
        cx: wr.right - wr.left,
        cy: wr.bottom - wr.top,
    };
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(
            h,
            None,
            Some(&dst),
            Some(&sz),
            Some(MEMDC.get()),
            Some(&src),
            COLORREF(0),
            Some(&bf),
            ULW_ALPHA,
        );
    }
}
