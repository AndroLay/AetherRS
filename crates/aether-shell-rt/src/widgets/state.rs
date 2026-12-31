//! What more than one part of the widgets needs.

use aether_widget_sdk::{BoardConfig, Rect, WidgetBoard, WidgetSpec};
use aether_widget_sdk::edit::History;
use crate::prelude::*;
use super::act::ActionHit;
use super::bar_desks::DesksState;
use super::bar_edit::BarEditState;
use super::busy::Busy;
use super::face_calendar::MonthState;
use super::face_cores::Cores;
use super::history::Desk;
use super::kit::Blends;
use super::moving::MovingState;
use super::shelf::ShelfState;
use super::stage::Stage;
use super::studio_layout::StudioState;

/// What more than one part of the widgets needs. Each part declares its own in its own file.
pub(super) struct Widgets {
    pub(super) board: RefCell<WidgetBoard>,
    /// Maps each widget slot `0..MAX_WIDGET_SLOTS` to an active widget ID (if assigned).
    pub(super) ids: RefCell<Vec<Option<String>>>,
    /// External widgets pushed over `\\.\pipe\aether-widgets`.
    pub(super) external: RefCell<Vec<WidgetSpec>>,
    /// Clickable action hit rectangles computed during the last `widget_draw` for each slot.
    pub(super) hits: RefCell<Vec<Vec<ActionHit>>>,
    /// Optional background click action for each slot.
    pub(super) background_acts: RefCell<Vec<Option<String>>>,
    /// Widget -> the program that sent it.
    pub(super) owners: RefCell<Vec<(String, String)>>,
    /// The part of the main screen without a taskbar, when the widgets of a ready-made layout were placed in it.
    pub(super) area: Cell<Rect>,
    /// The two guide lines: vertical, horizontal.
    pub(super) guides: Cell<[HWND; 2]>,
    pub(super) history: RefCell<History<Desk>>,
    pub(super) stage: RefCell<Option<Stage>>,
    pub(super) studio: RefCell<StudioState>,
    /// The letters of the widget that is drawn now (`WidgetStyle::letters`).
    pub(super) letters: Cell<u8>,
    pub(super) blends: RefCell<Blends>,
    pub(super) busy: RefCell<Busy>,
    pub(super) cores: RefCell<Cores>,
    pub(super) bar: BarEditState,
    pub(super) desks: DesksState,
    pub(super) month: MonthState,
    pub(super) moving: MovingState,
    pub(super) shelf: ShelfState,
}

impl Widgets {
    const fn new() -> Self {
        Self {
            board: RefCell::new(WidgetBoard {
                config: BoardConfig { snap_to_grid: true, grid_size: 16, locked: false },
                items: Vec::new(),
            }),
            ids: RefCell::new(Vec::new()),
            external: RefCell::new(Vec::new()),
            hits: RefCell::new(Vec::new()),
            background_acts: RefCell::new(Vec::new()),
            owners: RefCell::new(Vec::new()),
            area: Cell::new(Rect::new(0, 0, 0, 0)),
            guides: Cell::new([HWND(std::ptr::null_mut()); 2]),
            history: RefCell::new(History::new()),
            stage: RefCell::new(None),
            studio: RefCell::new(StudioState::new()),
            letters: Cell::new(0),
            blends: RefCell::new(Blends::NEW),
            busy: RefCell::new(Busy::NEW),
            cores: RefCell::new(Cores::NEW),
            bar: BarEditState::new(),
            desks: DesksState::new(),
            month: MonthState::new(),
            moving: MovingState::new(),
            shelf: ShelfState::new(),
        }
    }
}

/// There is one set of widgets in a process. Only the UI thread uses it.
pub(super) static WG: SyncCell<Widgets> = SyncCell::new(Widgets::new());
