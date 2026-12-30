//! The numbers of everything in the notch that can be clicked. Ranges must not overlap.

pub(super) const NI_PREV: i32 = 1; // 1..3: back, play or pause, next
pub(super) const NI_NEXT: i32 = 3;
pub(super) const NI_MEDIA: i32 = 4;
pub(super) const NI_TAB: i32 = 10;
pub(super) const NI_RING: i32 = 20;
pub(super) const NI_FSKIP: i32 = 22;
pub(super) const NI_PMTOG: i32 = 23;
pub(super) const NI_PMGO: i32 = 30;
pub(super) const NI_PMSTOP: i32 = 31;
pub(super) const NI_FDOWN: i32 = 400; // 400..403: focus tab, less in this row (work, rest, long rest, rounds)
pub(super) const NI_FUP: i32 = 410; // 410..413: more
pub(super) const NI_FVAL: i32 = 420; // 420..422: type the length
pub(super) const NI_NOTE: i32 = 40;
pub(super) const NI_NOTEFILE: i32 = 41;
pub(super) const NI_SEEK: i32 = 42; // click on the media progress bar: seek to position
pub(super) const NI_NOTEROW: i32 = 50; // 50..54
pub(super) const NI_SYS: i32 = 60;
pub(super) const NI_NET: i32 = 61;
pub(super) const NI_BAT: i32 = 62;
pub(super) const NI_MUTE: i32 = 63;
pub(super) const NI_VOLTRK: i32 = 64;
pub(super) const NI_SYS_MEDIA: i32 = 65; // "Media" chip on the System card: enable/disable the media island
pub(super) const NI_SYS_ALWAYS: i32 = 66; // "Auto-hide"/"Always show" chip on the System card: notchalways
pub(super) const NI_SYS_LYR: i32 = 67; // "Lyrics" chip in the notch Settings panel: notchlyrics
pub(super) const NI_SYS_MEDTEMP: i32 = 68; // "Keep"/"Temporary" chip in the notch Settings panel: notchmedtemp
pub(super) const NI_SET: i32 = 94; // gear button: open/close the notch Settings panel
pub(super) const NI_SET_NOTIF: i32 = 95; // Settings panel: open Windows Notification settings
pub(super) const NI_BODY: i32 = 70;
pub(super) const NI_NOTIF: i32 = 71; // notification card in the HUD: open its app
pub(super) const NI_NOTIF_ROW: i32 = 80; // 80..91: notification rows (single click expands wider, double click opens)
pub(super) const NI_NOTIF_DISMISS: i32 = 300; // 300..311: per-row dismiss / Delete buttons
pub(super) const NI_NOTIF_HUD_X: i32 = 315; // dismiss button on live HUD notification card
pub(super) const NI_NOTIF_SRC: i32 = 320; // 320..331: clickable App · Source badges
pub(super) const NI_NOTIF_OPEN: i32 = 340; // 340..351: expanded card Open buttons
pub(super) const NI_NOTIF_COPY: i32 = 360; // 360..371: expanded card Copy buttons
pub(super) const NI_ACT_OPEN: i32 = 130; // external Aether Island IPC v2 activity card: open validated deep_link
pub(super) const NI_ACT_DISMISS: i32 = 131; // dismiss active external Aether Island activity
pub(super) const NI_ACT_BTN: i32 = 132; // 132..134: up to 3 IPC v2 action callback buttons
// Notch Drop Shelf (multi-file / app hold tray for drag-out, Copy, and Move)
pub(super) const NTT_SHELF: i32 = 5;
pub(super) const NTT_CUSTOM: i32 = 7;
// Inline Notch Edit Mode controls (600..690, collision-free)
pub(super) const NI_EDIT: i32 = 600;
pub(super) const NI_EDIT_DONE: i32 = 601;
pub(super) const NI_EDIT_RESET: i32 = 602;
pub(super) const NI_EDIT_SZ_DN: i32 = 603;
pub(super) const NI_EDIT_SZ_UP: i32 = 604;
pub(super) const NI_EDIT_W_DN: i32 = 605;
pub(super) const NI_EDIT_W_UP: i32 = 606;
pub(super) const NI_EDIT_H_DN: i32 = 607;
pub(super) const NI_EDIT_H_UP: i32 = 608;
pub(super) const NI_EDIT_GAP_DN: i32 = 609;
pub(super) const NI_EDIT_GAP_UP: i32 = 610;
pub(super) const NI_EDIT_ALIGN: i32 = 612; // 612..614: Left, Center, Right
pub(super) const NI_EDIT_MAIN: i32 = 616;  // set active page as Main Page
pub(super) const NI_EDIT_RENAME: i32 = 617; // start/commit inline rename of active page
pub(super) const NI_EDIT_CUSTOM_ADD: i32 = 618; // add/toggle custom page
pub(super) const NI_EDIT_PAGE: i32 = 620;  // 620..627: enable/disable page by PAGES index
pub(super) const NI_EDIT_CARD: i32 = 640;  // 640..643: toggle/restore card by CARDS index
pub(super) const NI_EDIT_HIDE_CARD: i32 = 650; // 650..653: hide a card directly on the Notch
// Floating Notch Edit Studio controls (Part C: 4-tab visual studio directly below live Notch)
pub(super) const NI_EDIT_TAB: i32 = 660;       // 660..663: Layout & Cards | Appearance | Type & Motion | Sound & Alerts
pub(super) const NI_EDIT_ALL_SET: i32 = 665;   // Open full Settings > Personalisation > Notch
pub(super) const NI_EDIT_SHAPE: i32 = 670;     // 670..672: Floating | Attached | Flat Top
pub(super) const NI_EDIT_PAD_DN: i32 = 674;
pub(super) const NI_EDIT_PAD_UP: i32 = 675;
pub(super) const NI_EDIT_RAD_DN: i32 = 676;
pub(super) const NI_EDIT_RAD_UP: i32 = 677;
pub(super) const NI_EDIT_BORDER: i32 = 680;    // 680..682: Off | Subtle | Accent
pub(super) const NI_EDIT_SHADOW: i32 = 684;    // 684..686: 0% | 50% | 100%
pub(super) const NI_EDIT_ANIM: i32 = 688;      // 688..691: Spring | Smooth | Fast | Off
pub(super) const NI_EDIT_SOUND_TEST: i32 = 694;
pub(super) const NI_EDIT_SOUND_OPEN: i32 = 695;
pub(super) const NI_EDIT_NOTIF_OPEN: i32 = 696;
pub(super) const NI_EDIT_RAD_SL: i32 = 710;    // 710..715: 8, 12, 16, 22, 28, 32 px
pub(super) const NI_EDIT_PAD_SL: i32 = 716;    // 716..720: 8, 12, 14, 18, 22 px
pub(super) const NI_EDIT_GAP_SL: i32 = 722;    // 722..726: 6, 9, 12, 16, 20 px
pub(super) const NI_EDIT_SHAD_SL: i32 = 728;   // 728..732: 0, 25, 50, 75, 100 %
pub(super) const NI_EDIT_ACC_SL: i32 = 734;    // 734=Auto, 735..740=accent swatches
pub(super) const NI_SHELF_DRAG_ALL: i32 = 140;
pub(super) const NI_SHELF_COPY_ALL: i32 = 141;
pub(super) const NI_SHELF_CUT_ALL: i32 = 142;
pub(super) const NI_SHELF_CLEAR: i32 = 143;
pub(super) const NI_SHELF_ITEM: i32 = 150; // 150..213 (up to 64 items)
pub(super) const NI_SHELF_DEL: i32 = 220; // 220..283 (remove single item)
/// Notifications tab in the open notch.
pub(super) const NTT_NOTIF: i32 = 3;
pub(super) const NI_NOTIF_CLEAR: i32 = 92;
pub(super) const NI_NOTIF_CENTER: i32 = 93;
/// Calendar tab in the open notch: clean native monthly calendar + local agenda (no Google/Outlook/iCloud clutter).
pub(super) const NTT_CAL: i32 = 4;
pub(super) const NI_CAL_SYNC: i32 = 120;
pub(super) const NI_CAL_FEEDS: i32 = 121;
pub(super) const NI_CAL_EV: i32 = 122; // 122..125 (up to 4 upcoming rows)
pub(super) const NI_CAL_PREV: i32 = 126;
pub(super) const NI_CAL_NEXT: i32 = 127;
pub(super) const NI_CAL_TODAY: i32 = 128;
pub(super) const NI_NOTECOPY: i32 = 850;
pub(super) const NI_NOTEDEL: i32 = 860;
pub(super) const NI_NOTECLEAR: i32 = 870;
// Open card: tab bar, clock/date, status cluster, tab content, then the note row
// ---------------------------------------------------------------- notch Settings
// Windows 11 Settings style: section navigation on the left, rows (title + description) with a toggle or segmented control
// on the right. The old ids (NI_SYS_*) are kept so System card click handling does not change.
pub(super) const NI_ST_SEC: i32 = 100; // 100..103: section navigation
pub(super) const NI_ST_HUD: i32 = 104; // notchhud: volume, brightness, battery, status messages
pub(super) const NI_ST_NOTIF: i32 = 105; // notchnotif: app notifications through the notch
pub(super) const NI_ST_ONLY: i32 = 106; // notchonly: hide Windows banners
pub(super) const NI_ST_FSV: i32 = 110; // 110..112: notchfsvideo 0/1/2
pub(super) const NI_ST_FSG: i32 = 113; // 113..115: notchfsgame 0/1/2
pub(super) const NI_ST_STYLE: i32 = 116; // 116..120: notchstyle 0..4
pub(super) const NI_ST_OP: i32 = 121; // 121..125: notchopacity 40/60/75/84/100
pub(super) const NI_ST_COL: i32 = 126; // 126..130: notchcolor 5 presets
pub(super) const NI_ST_HOLD: i32 = 135; // 135..138: notchhold
pub(super) const NTT_DOWN: i32 = 6;
pub(super) const NI_DL_OPEN: i32 = 430; // 430..437: a finished file
pub(super) const NI_DL_SHOW: i32 = 440; // 440..447: its folder
pub(super) const NI_DL_RUN: i32 = 450; // 450..453: what is running, where it lands
pub(super) const NI_DL_FOLDER: i32 = 460;
pub(super) const NI_DL_DISMISS: i32 = 461; // 461..468: dismiss a finished file from the list
pub(super) const NI_DL_CLEAR: i32 = 469;
