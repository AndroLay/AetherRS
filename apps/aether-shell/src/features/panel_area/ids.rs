//! The numbers of the click boxes in a panel. All panels share one row of numbers.

use aether_shell_rt::prelude::*;

// ---- Panels and ids of their elements ----
pub const PAN_MARGIN: i32 = 24;
pub const PAN_RADIUS: i32 = 24;
pub const PAN_RISE: i32 = 14;
pub const PAN_EDGE: i32 = 12;
pub const PAN_GAP: i32 = 8;
pub const PAN_ID_QS_TILE: i32 = 100;
pub const PAN_ID_VOL_TRACK: i32 = 200;
pub const PAN_ID_VOL_MUTE: i32 = 201;
pub const PAN_ID_QS_SET: i32 = 202;
pub const PAN_ID_BRI_TRACK: i32 = 203;
pub const PAN_ID_QS_AUDIO: i32 = 204;
pub const PAN_ID_BRI_ICON: i32 = 205;
pub const PAN_ID_QS_WINDOWS: i32 = 206;
pub const PAN_ID_QS_EDIT: i32 = 207;
pub const PAN_ID_QS_RESET: i32 = 208;
pub const PAN_ID_START_Q: i32 = 900;
/// Shown while a Windows update waits for a restart.
pub const PAN_ID_START_UPD_RESTART: i32 = 960;
pub const PAN_ID_START_UPD_OFF: i32 = 961;
pub const PAN_ID_START_WINDOWS: i32 = 962;
pub const PAN_ID_START_Q_CLEAR: i32 = 963;
pub const PAN_ID_START_LOCK: i32 = 964;
pub const PAN_ID_START_FOOT_EXP: i32 = 965;
pub const PAN_ID_START_FOOT_DOCS: i32 = 966;
pub const PAN_ID_START_FOOT_DL: i32 = 967;
pub const PAN_ID_START_FOOT_PIC: i32 = 968;
pub const PAN_ID_START_SIDE_COLLAPSE: i32 = 969;
pub const PAN_ID_START_SIDE_TAB: i32 = 970; // 970=Phone, 971=Notes, 972=Files
pub const PAN_ID_START_PIN_ADD: i32 = 974;
pub const PAN_ID_START_PIN_EXPAND: i32 = 975;
pub const PAN_ID_START_VIEW_MODE: i32 = 976; // 976=Category, 977=Grid, 978=List A-Z
pub const PAN_ID_START_FILTER: i32 = 980; // 980=All, 981=AetherRS, 982=Apps, 983=Tools
pub const PAN_ID_START_FOLDER_CLOSE: i32 = 985;
pub const PAN_ID_START_FOLDER_ADD: i32 = 986;
pub const PAN_ID_START_FOLDER_RENAME: i32 = 987;
pub const PAN_ID_START_FOLDER_BACK: i32 = 988;
pub const PAN_ID_START_NOTE_NEW: i32 = 989;
pub const PAN_ID_START_NOTE_OPEN: i32 = 990;
pub const PAN_ID_START_FOLDER: i32 = 2500; // 2500..2532 pin folders
pub const PAN_ID_START_FITEM: i32 = 2600; // 2600..2632 items in open folder
pub const PAN_ID_START_FDEL: i32 = 2650; // 2650..2682 remove item from open folder
pub const PAN_ID_START_ALL_PIN: i32 = 11000; // 11000 + i: inline Pin button on All row i
pub const PAN_ID_START_ALL_MENU: i32 = 16000; // 16000 + i: inline '...' menu on All row i
pub const PAN_ID_START_PHONE: i32 = 901;
pub const PAN_ID_START_GEAR: i32 = 902;
pub const PAN_ID_START_USER: i32 = 903;
pub const PAN_ID_START_NL: i32 = 904;
pub const PAN_ID_START_POWER: i32 = 905;
pub const PAN_ID_START_SLEEP: i32 = 906;
pub const PAN_ID_START_RESTART: i32 = 907;
pub const PAN_ID_START_OFF: i32 = 908;
pub const PAN_ID_START_YES: i32 = 909;
pub const PAN_ID_START_NO: i32 = 910;
pub const PAN_ID_START_DISMISS: i32 = 911;
pub const PAN_ID_START_PMENU: i32 = 912;
pub const PAN_ID_START_FILES: i32 = 913;
pub const PAN_ID_START_OPEN: i32 = 914;
pub const PAN_ID_START_ALL_VIEW: i32 = 915;
pub const PAN_ID_START_HOME: i32 = 916;
pub const PAN_ID_START_QL_ADD: i32 = 917;
pub const PAN_ID_START_QL_EDIT: i32 = 918;
pub const PAN_ID_START_QL_OPEN: i32 = 920; // 920..936 (up to 16 quick links)
pub const PAN_ID_START_QL_DEL: i32 = 940; // 940..956 (remove button per quick link)
pub const PAN_ID_START_PIN: i32 = 1000;
pub const PAN_ID_START_REC: i32 = 2000;
pub const PAN_ID_START_RES: i32 = 3000;
pub const PAN_ID_START_ALL_APP: i32 = 5000;
pub const PAN_ID_START_ALPHA: i32 = 10000;
pub const QS_ON_INK: D2D1_COLOR_F = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
pub static START_CONTEXT_MENU_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PAN_HOV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static PAN_DRAG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
