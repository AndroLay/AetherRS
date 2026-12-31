//! What more than one part of the notch needs: whether it is open, what is below the pointer, what is dragged.

use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::Foundation::POINT;
use crate::prelude::*;
use super::calendar::CalendarState;
use super::edit::EditState;
use super::focus::FocusState;
use super::hud::HudState;
use super::messages::MessageState;
use super::notes::NotesState;
use super::place::EdgeHold;
use super::settings_tab::SettingsState;
use super::shelf::ShelfState;
use super::shelf_drag::DropState;
use super::song::SongState;

// ---------------------------------------------------------------- constants and globals
// Notch control IDs (the NI_* enum in the source). Used only in this file.
/// Room around the open panel for its shadow (96-DPI units).
pub(super) const NT_SHADOW: f32 = 18.0;

#[derive(Clone, Copy, Default)]
pub(super) struct NtGeo {
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) rad: f32,
    pub(super) e: f32,
    pub(super) a: f32,
    /// How far below the edge of the screen.
    pub(super) y: f32,
    /// 0: a hanging shape is part of the edge above it. 1: it has left it and is round at the top as well.
    pub(super) loose: f32,
}

pub(super) const NT_GEO_ZERO: NtGeo = NtGeo { w: 0.0, h: 0.0, rad: 0.0, e: 0.0, a: 0.0, y: 0.0, loose: 0.0 };
// Notch state used by other files.
pub static NT_STATE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NT_IDLE));
/// What more than one part of the notch needs. Each page declares its own part in its own file.
pub(super) struct Notch {
    pub(super) edge: Cell<EdgeHold>,
    pub(super) poll_ms: Cell<u32>,
    /// Where the pointer was at the last check, and since when.
    pub(super) still: Cell<(POINT, u64)>,
    /// The checks stopped until the mouse moves (`crate::mouse_rest`).
    pub(super) asleep: Cell<bool>,
    pub(super) shown: Cell<bool>,
    /// Where the notch is still has to be said (`hint`).
    pub(super) hint: Cell<bool>,
    pub(super) hover_peek: Cell<bool>,
    /// temporary peek (new song / play-pause change) uses the full view, not compact
    pub(super) full: Cell<bool>,
    pub(super) no_hit: Cell<bool>,
    pub(super) prev: Cell<i32>,
    pub(super) tab: Cell<i32>,
    /// Notch Settings panel (gear button in the tab row); replaces the tab content while open.
    pub(super) settings_open: Cell<bool>,
    pub(super) target: Cell<NtGeo>,
    pub(super) progress: Cell<f32>,
    pub(super) hits: Cell<i32>,
    /// What is switched on or chosen on this picture, for screen readers (`spoken`).
    pub(super) chosen: RefCell<Vec<i32>>,
    /// How what is drawn now lies in the notch, `(x, y, scale)`: only the panel for arranging has a place of its own.
    pub(super) hit_space: Cell<(f32, f32, f32)>,
    pub(super) hover: Cell<i32>,
    pub(super) down: Cell<i32>,
    pub(super) origin_x: Cell<f32>,
    pub(super) origin_y: Cell<f32>,
    pub(super) started_at: Cell<u64>,
    pub(super) seconds: Cell<u32>,
    /// X of the last click (window coordinates) for seeking on the progress bar (NI_SEEK).
    pub(super) click_x: Cell<f32>,
    /// The cards on the main page and where they stand, for the right mouse button.
    pub(super) columns: RefCell<Vec<(usize, (f32, f32))>>,
    /// Effective notch mode: 0 = normal, 1 = full screen (notifications & status only), 2 = full screen (media too).
    pub(super) full_screen: Cell<u8>,
    pub(super) calendar: CalendarState,
    pub(super) edit: EditState,
    pub(super) focus: FocusState,
    pub(super) hud: HudState,
    pub(super) msg: MessageState,
    pub(super) notes: NotesState,
    pub(super) settings: SettingsState,
    pub(super) shelf: ShelfState,
    pub(super) drop: DropState,
    pub(super) song: SongState,
}

impl Notch {
    const fn new() -> Self {
        Self {
            edge: Cell::new(EdgeHold { since: None, blocked: false }),
            poll_ms: Cell::new(0),
            still: Cell::new((POINT { x: i32::MIN, y: 0 }, 0)),
            asleep: Cell::new(false),
            shown: Cell::new(false),
            hint: Cell::new(false),
            hover_peek: Cell::new(false),
            full: Cell::new(false),
            no_hit: Cell::new(false),
            prev: Cell::new(NT_IDLE),
            tab: Cell::new(NTT_HOME),
            settings_open: Cell::new(false),
            target: Cell::new(NT_GEO_ZERO),
            progress: Cell::new(1.0),
            hits: Cell::new(0),
            chosen: RefCell::new(Vec::new()),
            hit_space: Cell::new((0.0, 0.0, 1.0)),
            hover: Cell::new(-1),
            down: Cell::new(-1),
            origin_x: Cell::new(0.0),
            origin_y: Cell::new(0.0),
            started_at: Cell::new(0),
            seconds: Cell::new(0),
            click_x: Cell::new(0.0),
            columns: RefCell::new(Vec::new()),
            full_screen: Cell::new(0),
            calendar: CalendarState::new(),
            edit: EditState::new(),
            focus: FocusState::new(),
            hud: HudState::new(),
            msg: MessageState::new(),
            notes: NotesState::new(),
            settings: SettingsState::new(),
            shelf: ShelfState::new(),
            drop: DropState::new(),
            song: SongState::new(),
        }
    }
}

/// The one notch there is. Only the UI thread uses it.
pub(super) static NOTCH: SyncCell<Notch> = SyncCell::new(Notch::new());

pub static NT_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

pub(super) fn nt_tick64() -> u64 {
    // SAFETY: GetTickCount64 has no arguments and no preconditions.
    unsafe { GetTickCount64() }
}

pub(super) fn nt_local_time() -> SYSTEMTIME {
    // SAFETY: GetLocalTime has no arguments and no preconditions.
    unsafe { GetLocalTime() }
}

// True when the notch window exists and is still a live Win32 HWND.
pub(super) fn nt_alive() -> bool {
    let h = NT_WND.get();
    !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool()
}

pub(super) const NT_ANIM_MS: i32 = 180;
pub(super) const NT_GROW_MS: i32 = 260;
pub(super) const NT_MAXHIT: i32 = 160;
// Enumerations.
pub(super) const NT_IDLE: i32 = 0;
pub(super) const NT_PEEK: i32 = 1;
pub(super) const NT_HUD: i32 = 2;
pub(super) const NT_OPEN: i32 = 3;
pub(super) const HUD_VOL: i32 = 0;
pub(super) const HUD_BRI: i32 = 1;
pub(super) const HUD_MSG: i32 = 2;
/// A card for a Windows notification (notifications/ → notch_notify).
pub(super) const HUD_NOTIF: i32 = 3;
pub(super) const NTT_HOME: i32 = 0;
pub(super) const NTT_TIMER: i32 = 1;
pub(super) const NTT_NOTES: i32 = 2;
