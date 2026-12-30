//! What the calendar remembers while it is open, and the numbers of what can be clicked.

use crate::cal_logic::W12Day;

pub const ID_PREV: i32 = 500;
pub const ID_NEXT: i32 = 501;
pub const ID_TODAY: i32 = 502;
pub const ID_DAY: i32 = 510; // 510..551 (42 grid cells)
pub const ID_SYNC: i32 = 560;
pub const ID_FEEDS: i32 = 561;
pub const ID_EV: i32 = 562; // 562..564 (up to 3 agenda rows)
pub const ID_CLEAR: i32 = 566;
pub const ID_DND: i32 = 567;
pub const ID_FOC_DN: i32 = 568;
pub const ID_FOC_UP: i32 = 569;
pub const ID_FOC_GO: i32 = 570;
pub const ID_FOC_STOP: i32 = 571;
pub const ID_NEW: i32 = 572;
pub const ID_EDIT: i32 = 573; // 573..575: the same rows, to change them
pub const CARDS_MAX: i32 = 20;
pub const ID_CARD_ROW: i32 = 600; // 600..619: single click expands wider, double click opens
pub const ID_CARD_SRC: i32 = 630; // 630..649: clickable app/source badge (opens source app directly)
pub const ID_CARD_OPEN: i32 = 660; // 660..679: expanded card Open button
pub const ID_CARD_COPY: i32 = 690; // 690..709: expanded card Copy button
pub const ID_CARD_X: i32 = 720; // 720..739: Delete / dismiss single notification
pub const ID_GROUP: i32 = 750; // 750..769: toggle expand/collapse app group
pub const ID_GROUP_X: i32 = 780; // 780..799: clear entire app notification group

pub struct State {
    /// The month on screen: year and month. Year 0: not set since the calendar opened.
    pub month: (i32, i32),
    /// The day whose events are listed: year, month and day.
    pub selected: (i32, i32, i32),
    /// The days as they were drawn last.
    pub grid: [W12Day; 42],
    /// Where "Join" of the three rows leads. Empty: no button.
    pub event_urls: [String; 3],
    pub scroll: f32,
    pub scroll_max: f32,
    /// The notification that is shown in full, 0 for none.
    pub expanded: u64,
    /// The program whose notifications are unfolded, empty for none.
    pub open_group: String,
    /// The notification that was clicked last, and when.
    pub last_click: (u64, u64),
    /// The notification that was copied last, and when.
    pub copied: (u64, u64),
    /// The notifications and programs in the order they were drawn. The number of a click counts from here.
    pub shown_ids: Vec<u64>,
    pub shown_groups: Vec<String>,
}

impl State {
    pub const fn new() -> Self {
        Self {
            month: (0, 0),
            selected: (0, 0, 0),
            grid: [W12Day { y: 0, m: 0, d: 0, in_month: false }; 42],
            event_urls: [const { String::new() }; 3],
            scroll: 0.0,
            scroll_max: 0.0,
            expanded: 0,
            open_group: String::new(),
            last_click: (0, 0),
            copied: (0, 0),
            shown_ids: Vec::new(),
            shown_groups: Vec::new(),
        }
    }

    /// Something is unfolded, so that the panel has to be larger.
    pub fn unfolded(&self) -> bool {
        self.expanded != 0 || !self.open_group.is_empty()
    }
}
