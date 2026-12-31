//! The numbers of everything in the notch that can be clicked, and of its pages.

/// `NAME = first number, how many;`. A number that two things would share does not compile: a click on one of them would
/// do what the other one does.
macro_rules! ids {
    ($($name:ident = $first:literal $(, $many:literal)?;)*) => {
        $(pub(super) const $name: i32 = $first;)*
        const _: () = {
            let all = [$(($first, 1 $(* $many)?)),*];
            let mut i = 0;
            while i < all.len() {
                let mut j = i + 1;
                while j < all.len() {
                    let apart = all[i].0 + all[i].1 <= all[j].0 || all[j].0 + all[j].1 <= all[i].0;
                    assert!(apart, "two things in the notch have the same number");
                    j += 1;
                }
                i += 1;
            }
        };
    };
}

ids! {
    // Always there.
    NI_TAB = 10, 8;
    NI_BODY = 70;
    NI_NOTHING = 98; // something that can't be used now
    NI_SET = 94; // gear button: open/close the notch Settings panel

    // Songs.
    NI_PREV = 1, 2; // back, and play or pause
    NI_NEXT = 3;
    NI_MEDIA = 4;
    NI_SEEK = 42; // click on the media progress bar: seek to position

    // Activities of other programs (`island_host`).
    NI_ACT_OPEN = 130; // external Aether Island IPC v2 activity card: open validated deep_link
    NI_ACT_DISMISS = 131; // dismiss active external Aether Island activity
    NI_ACT_BTN = 132, 3; // up to 3 IPC v2 action callback buttons

    // Timer.
    NI_RING = 20;
    NI_FSKIP = 22;
    NI_PMTOG = 23;
    NI_PMGO = 30;
    NI_PMSTOP = 31;
    NI_FDOWN = 400, 4; // focus tab, less in this row (work, rest, long rest, rounds)
    NI_FUP = 410, 4; // more
    NI_FVAL = 420, 3; // type the length

    // State of the PC.
    NI_SYS = 60;
    NI_NET = 61;
    NI_BAT = 62;
    NI_MUTE = 63;
    NI_VOLTRK = 64;

    // Notes.
    NI_NOTE = 40;
    NI_NOTEFILE = 41;
    NI_NOTEROW = 50, 5;
    NI_NOTECOPY = 850, 5;
    NI_NOTEDEL = 860, 5;
    NI_NOTECLEAR = 870;

    // Messages.
    NI_NOTIF = 71; // notification card in the HUD: open its app
    NI_NOTIF_ROW = 80, 12; // notification rows (single click expands wider, double click opens)
    NI_NOTIF_CLEAR = 92;
    NI_NOTIF_CENTER = 93;
    NI_NOTIF_DISMISS = 300, 12; // per-row dismiss / Delete buttons
    NI_NOTIF_HUD_X = 315; // dismiss button on live HUD notification card
    NI_NOTIF_SRC = 320, 12; // clickable App · Source badges
    NI_NOTIF_OPEN = 340, 12; // expanded card Open buttons
    NI_NOTIF_COPY = 360, 12; // expanded card Copy buttons
    NI_NOTIF_GROUP = 372, 12; // all messages of a program: open or fold them
    NI_NOTIF_GROUP_X = 385, 12; // put them all away

    // Calendar.
    NI_CAL_SYNC = 120;
    NI_CAL_FEEDS = 121;
    NI_CAL_EV = 122, 4; // up to 4 upcoming rows
    NI_CAL_PREV = 126;
    NI_CAL_NEXT = 127;
    NI_CAL_TODAY = 128;

    // Downloads.
    NI_DL_OPEN = 430, 8; // a finished file
    NI_DL_SHOW = 440, 8; // its folder
    NI_DL_RUN = 450, 4; // what is running, where it lands
    NI_DL_FOLDER = 460;
    NI_DL_DISMISS = 461, 8; // dismiss a finished file from the list
    NI_DL_CLEAR = 469;

    // Shelf.
    NI_SHELF_DRAG_ALL = 140;
    NI_SHELF_COPY_ALL = 141;
    NI_SHELF_CUT_ALL = 142;
    NI_SHELF_CLEAR = 143;
    NI_SHELF_ITEM = 150, 64; // up to 64 items
    NI_SHELF_DEL = 220, 64; // remove single item

    // The settings page.
    NI_SET_NOTIF = 95; // Settings panel: open Windows Notification settings
    NI_ST_CHIME = 96; // hear the notification sound
    NI_ST_SOUNDS = 97; // its page in Settings
    NI_ST_SEC = 100, 4; // section navigation

    // Arranging.
    NI_EDIT = 600; // start or stop arranging
    NI_EDIT_DONE = 601;
    NI_EDIT_RESET = 602;
    NI_EDIT_MAIN = 616; // set active page as Main Page
    NI_EDIT_RENAME = 617; // start/commit inline rename of active page
    NI_EDIT_PAGE = 620, 8; // enable/disable page by PAGES index
    NI_EDIT_CARD = 640, 4; // toggle/restore card by CARDS index
    NI_EDIT_HIDE_CARD = 650, 4; // hide a card directly on the Notch
    NI_EDIT_NOTE = 655; // the line for a quick note on the main page, on or off
    NI_EDIT_FINE = 656; // the sliders
    NI_EDIT_UNDO = 657;
    NI_EDIT_CANCEL = 658;
    NI_EDIT_PANEL = 659; // the panel itself: a click there does nothing
    NI_EDIT_TAB = 660, 3; // Layout & Cards | Appearance | Type & Motion
    NI_EDIT_PRESET = 670, 4;
    NI_EDIT_ALL_SET = 665; // Open full Settings > Personalisation > Notch

    // Numbers and choices of `notch_look`, see `choices`.
    NI_NUM = 1000, 10; // a slider each
    NI_PICK = 1400, 192;
    NI_FLAG = 1600, 10;
}

// Pages. `NTT_HOME` and the first ones are in `crate::state`.
pub(super) const NTT_NOTIF: i32 = 3;
pub(super) const NTT_CAL: i32 = 4;
pub(super) const NTT_SHELF: i32 = 5;
pub(super) const NTT_DOWN: i32 = 6;
pub(super) const NTT_CUSTOM: i32 = 7;
