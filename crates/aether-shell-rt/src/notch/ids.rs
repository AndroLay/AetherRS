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

    // State of the PC. The chips are on the settings page too.
    NI_SYS = 60;
    NI_NET = 61;
    NI_BAT = 62;
    NI_MUTE = 63;
    NI_VOLTRK = 64;
    NI_SYS_MEDIA = 65; // "Media" chip on the System card: enable/disable the media island
    NI_SYS_ALWAYS = 66; // "Auto-hide"/"Always show" chip on the System card: notchalways
    NI_SYS_LYR = 67; // "Lyrics" chip in the notch Settings panel: notchlyrics
    NI_SYS_MEDTEMP = 68; // "Keep"/"Temporary" chip in the notch Settings panel: notchmedtemp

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
    NI_ST_SEC = 100, 4; // section navigation
    NI_ST_HUD = 104; // notchhud: volume, brightness, battery, status messages
    NI_ST_NOTIF = 105; // notchnotif: app notifications through the notch
    NI_ST_ONLY = 106; // notchonly: hide Windows banners
    NI_ST_FSV = 110, 3; // notchfsvideo 0/1/2
    NI_ST_FSG = 113, 3; // notchfsgame 0/1/2
    NI_ST_HOLD = 135, 4; // notchhold
    NI_ST_STYLE = 500, 5; // notchstyle 0..4
    NI_ST_OP = 510, 5; // notchopacity 40/60/75/84/100
    NI_ST_COL = 520, 5; // notchcolor 5 presets

    // Arranging.
    NI_EDIT = 600; // start or stop arranging
    NI_EDIT_DONE = 601;
    NI_EDIT_RESET = 602;
    NI_EDIT_SZ_DN = 603;
    NI_EDIT_SZ_UP = 604;
    NI_EDIT_W_DN = 605;
    NI_EDIT_W_UP = 606;
    NI_EDIT_H_DN = 607;
    NI_EDIT_H_UP = 608;
    NI_EDIT_GAP_DN = 609;
    NI_EDIT_GAP_UP = 610;
    NI_EDIT_ALIGN = 612, 3; // Left, Center, Right
    NI_EDIT_MAIN = 616; // set active page as Main Page
    NI_EDIT_RENAME = 617; // start/commit inline rename of active page
    NI_EDIT_CUSTOM_ADD = 618; // add/toggle custom page
    NI_EDIT_PAGE = 620, 8; // enable/disable page by PAGES index
    NI_EDIT_CARD = 640, 4; // toggle/restore card by CARDS index
    NI_EDIT_HIDE_CARD = 650, 4; // hide a card directly on the Notch
    NI_EDIT_NOTE = 655; // the line for a quick note on the main page, on or off
    NI_EDIT_TAB = 660, 4; // Layout & Cards | Appearance | Type & Motion | Sound & Alerts
    NI_EDIT_ALL_SET = 665; // Open full Settings > Personalisation > Notch
    NI_EDIT_SHAPE = 670, 3; // Floating | Attached | Flat Top
    NI_EDIT_PAD_DN = 674;
    NI_EDIT_PAD_UP = 675;
    NI_EDIT_RAD_DN = 676;
    NI_EDIT_RAD_UP = 677;
    NI_EDIT_BORDER = 680, 3; // Off | Subtle | Accent
    NI_EDIT_SHADOW = 684, 3; // 0% | 50% | 100%
    NI_EDIT_ANIM = 688, 4; // Spring | Smooth | Fast | Off
    NI_EDIT_SOUND_TEST = 694;
    NI_EDIT_SOUND_OPEN = 695;
    NI_EDIT_NOTIF_OPEN = 696;
    NI_EDIT_RAD_SL = 710, 6; // 8, 12, 16, 22, 28, 32 px
    NI_EDIT_PAD_SL = 716, 5; // 8, 12, 14, 18, 22 px
    NI_EDIT_GAP_SL = 722, 5; // 6, 9, 12, 16, 20 px
    NI_EDIT_SHAD_SL = 728, 5; // 0, 25, 50, 75, 100 %
    NI_EDIT_ACC_SL = 734, 7; // automatic, then the six colours
}

// Pages. `NTT_HOME` and the first ones are in `crate::state`.
pub(super) const NTT_NOTIF: i32 = 3;
pub(super) const NTT_CAL: i32 = 4;
pub(super) const NTT_SHELF: i32 = 5;
pub(super) const NTT_DOWN: i32 = 6;
pub(super) const NTT_CUSTOM: i32 = 7;
