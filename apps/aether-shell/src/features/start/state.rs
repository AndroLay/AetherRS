//! What more than one part of Start needs.

use aether_shell_rt::prelude::*;
use crate::search::W12SearchFields;
use super::all_apps::{StAllAppRef, StAllRowMeta};
use super::folders::FolderState;
use super::home::ListState;
use super::hub::HubState;
use super::index::StIdx;
use super::phone::PhoneState;
use super::pin_drag::PinDragState;
use super::power::PowerState;
use super::quick_links::QuickLinkItem;
use super::results::ResultState;
use super::scroll::ScrollState;

pub(super) const ST_APP_INDEX_MAX: i32 = 4000;
/// What more than one part of Start needs. Each part declares its own in its own file.
pub(super) struct Start {
    /// The state of Start and its search. Copy values are in a Cell; lists and strings in a RefCell.
    pub(super) all: RefCell<Vec<StAllAppRef>>,
    pub(super) all_rows: RefCell<Vec<StAllRowMeta>>,
    pub(super) all_scroll: Cell<i32>,
    pub(super) all_selected: Cell<i32>,
    pub(super) index: RefCell<Vec<StIdx>>,
    pub(super) index_round: Cell<i32>,
    /// View mode for the All section: 0 = Category, 1 = Grid, 2 = List A-Z (default).
    pub(super) view: Cell<i32>,
    /// Filter chip for the All section: 0 = All, 1 = AetherRS, 2 = Apps, 3 = Tools.
    pub(super) filter: Cell<i32>,
    /// Whether Pinned grid shows all pinned items (true) or compact 2 rows (false).
    pub(super) pinned_open: Cell<bool>,
    /// Total scrollable height of the unified left column (updated on draw).
    pub(super) content_height: Cell<f32>,
    /// Visible viewport height of the unified left column (updated on draw).
    pub(super) view_height: Cell<f32>,
    /// Y offset (in content space) where the All list begins, for A-Z jumps & Show all.
    pub(super) all_top: Cell<f32>,
    pub(super) user: RefCell<[u16; 128]>,
    pub(super) user_known: Cell<bool>,
    /// Keyboard focus on the home page: 0..pins is Pinned, then Recent. -1 = no focus.
    pub(super) home_selected: Cell<i32>,
    pub(super) links: RefCell<Vec<QuickLinkItem>>,
    pub(super) settings: RefCell<Vec<W12SearchFields>>,
    pub(super) folders: FolderState,
    pub(super) lists: ListState,
    pub(super) hub: HubState,
    pub(super) phone: PhoneState,
    pub(super) drag: PinDragState,
    pub(super) power: PowerState,
    pub(super) scroll: ScrollState,
    pub(super) found: ResultState,
}

impl Start {
    const fn new() -> Self {
        Self {
            all: RefCell::new(Vec::new()),
            all_rows: RefCell::new(Vec::new()),
            all_scroll: Cell::new(0),
            all_selected: Cell::new(-1),
            index: RefCell::new(Vec::new()),
            index_round: Cell::new(0),
            view: Cell::new(2),
            filter: Cell::new(0),
            pinned_open: Cell::new(false),
            content_height: Cell::new(0.0),
            view_height: Cell::new(400.0),
            all_top: Cell::new(360.0),
            user: RefCell::new([0u16; 128]),
            user_known: Cell::new(false),
            home_selected: Cell::new(-1),
            links: RefCell::new(Vec::new()),
            settings: RefCell::new(Vec::new()),
            folders: FolderState::new(),
            lists: ListState::new(),
            hub: HubState::new(),
            phone: PhoneState::new(),
            drag: PinDragState::new(),
            power: PowerState::new(),
            scroll: ScrollState::new(),
            found: ResultState::new(),
        }
    }
}

/// There is one Start. Only the UI thread uses it.
pub(super) static START: SyncCell<Start> = SyncCell::new(Start::new());

pub(super) const FS_MAXHITS: i32 = 20;
pub(super) const FS_PATH: i32 = 1024;
pub(super) static FS_GEN: crate::sync::AtomicI32Cell = crate::sync::AtomicI32Cell::new(0);
pub(super) static FS_RUNNING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub static ST_ALL_APPS_MODE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static ST_HITS_Q: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_Q_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_NL_ICON_TRIED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
