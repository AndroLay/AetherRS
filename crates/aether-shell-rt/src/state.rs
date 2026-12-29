//! Shared state and constants of the shell. Only the thread that draws touches it (`SyncCell`).

use std::cell::{Cell, RefCell};
use std::sync::atomic::AtomicI32;

use windows::core::{GUID, IInspectable};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, PROPERTYKEY, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteTextFormat};
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::Imaging::IWICImagingFactory;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::IMMDeviceEnumerator;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::sync::SyncCell;

// ---- Window messages (WM_APP + n) ----
pub const WM_W12_RENDER: u32 = WM_APP + 40;
pub const WM_APPBAR: u32 = WM_APP + 1;
pub const WM_VOLCHG: u32 = WM_APP + 2;
pub const WM_NETCHG: u32 = WM_APP + 3;
pub const WM_PEEK: u32 = WM_APP + 10;
pub const WM_SETMODE: u32 = WM_APP + 11;
pub const WM_WINKEY: u32 = WM_APP + 12;
pub const WM_W12_BRI: u32 = WM_APP + 13;
pub const WM_W12_APPIDX: u32 = WM_APP + 14;
pub const WM_W12_RADIO: u32 = WM_APP + 15;
pub const WM_W12_WLAN: u32 = WM_APP + 16;
pub const WM_W12_MEDIAEV: u32 = WM_APP + 17;
pub const WM_W12_NLRESULT: u32 = WM_APP + 18;
pub const WM_W12_SHELLKEY: u32 = WM_APP + 19;
pub const WM_W12_TASK: u32 = WM_APP + 20;
pub const WM_W12_WALL: u32 = WM_APP + 21;
pub const WM_W12_FXHITS: u32 = WM_APP + 23;
pub const WM_W12_WALLCHG: u32 = WM_APP + 24;
pub const WM_W12_DIAG: u32 = WM_APP + 25;
pub const WM_W12_NEEDEXP: u32 = WM_APP + 26;
/// New Windows notifications wait in notif_worker's queue.
pub const WM_W12_NOTIF: u32 = WM_APP + 27;
/// Volume keys or wheel: wp = APPCOMMAND_VOLUME_UP/DOWN/MUTE. Sent by the keyboard hook (core_c4b.rs), which swallows
/// the key, so Windows' own volume display doesn't appear.
pub const WM_W12_VOLKEY: u32 = WM_APP + 28;
/// The lyrics of this song have arrived (lyrics.rs); the UI only has to draw the notch again.
pub const WM_W12_LYRIC: u32 = WM_APP + 29;
/// The shell's message about the Start Menu folders/AppsFolder (start.rs `st_idx_register_notify`).
pub const WM_W12_STARTNOTIFY: u32 = WM_APP + 30;
/// UWP host events (uwp_host.rs): WPARAM = event, LPARAM = event data.
pub const WM_W12_UWPHOST: u32 = WM_APP + 31;
/// "Open this target" request from another AetherRS program; LPARAM = Box<String> (receiver frees it).
pub const WM_W12_OPEN: u32 = WM_APP + 32;
/// Desktop slideshow worker finished (slideshow.rs): WPARAM = 1 when the image changed, LPARAM = next step in ms
/// (0 = slideshow off).
pub const WM_W12_SLIDESHOW: u32 = WM_APP + 33;
/// Ctrl+Shift+Esc intercepted by keyboard hook when `[apps] taskmgr` is enabled.
pub const WM_W12_TASKMGR: u32 = WM_APP + 34;
/// Calendar iCal feeds finished syncing on a background thread (cal_sync.rs).
pub const WM_W12_CALSYNC: u32 = WM_APP + 35;
/// External desktop widget IPC message arrived on `\\.\pipe\aether-widgets` (widgets.rs).
pub const WM_W12_WIDGET_IPC: u32 = WM_APP + 36;
/// A launch worker handed targets back (`hotkeys::open_rest_deliver`).
pub const WM_W12_OPENREST: u32 = WM_APP + 44;
/// An icon from the thread that reads them (icon_worker.rs).
pub const WM_W12_ICON: u32 = WM_APP + 46;
/// The small picture of a new wallpaper is ready.
pub const WM_W12_GLASS: u32 = WM_APP + 47;
pub const WM_W12_ISLAND: u32 = WM_APP + 37;
/// From aetherboot at sign-in, while the shell runs beside Explorer. wParam: 1 = Explorer is about to go, 2 = it has
/// gone, become the desktop, 3 = it stays after all.
pub const WM_W12_TAKEOVER: u32 = WM_APP + 45;
/// USB device / printer arrival notice delivered onto the shell UI thread.
pub const WM_W12_PRINTER_TOAST: u32 = WM_APP + 48;
/// Print spooler status/job-count changed (event-driven from `FindFirstPrinterChangeNotification`).
pub const WM_W12_PRINTER_UPD: u32 = WM_APP + 49;

// ---- Timer ----
pub const T_CLOCK: i32 = 1;
pub const T_STATUS: i32 = 2;
pub const T_MEDIA: i32 = 3;
pub const T_MEDIA_FAST: i32 = 4;
pub const T_REFRESH: i32 = 5;
pub const T_ANIM: i32 = 6;
pub const T_TIP: i32 = 7;
pub const T_TRIM: i32 = 8;
pub const T_PEEK: i32 = 9;
pub const T_FGPOLL: i32 = 10;
pub const T_TRAYSYNC: i32 = 11;
pub const T_MINANIM: i32 = 12;
pub const T_QUIET: i32 = 13;
pub const T_SYSW: i32 = 14;
pub const T_NL: i32 = 15;
pub const T_NL_ICON: i32 = 16;
pub const T_WALLPAPER: i32 = 17;
pub const T_START_TRIM: i32 = 18;
pub const T_FSSTART: i32 = 19;
pub const T_DIAG: i32 = 20;
/// Internet check (net_watch.rs).
pub const T_NETCHK: i32 = 21;
/// Smooth scrolling and entrance of "All apps" (start_draw.rs).
pub const T_ALLSCROLL: i32 = 22;
/// Waits after a change of the Start Menu before the programs are scanned (start.rs).
pub const T_APPIDX_DEBOUNCE: i32 = 23;
/// Regular scan of the programs, for Store apps and packages that send no message.
pub const T_APPIDX_POLL: i32 = 25;
/// Desktop widgets that move every second (second hand, running focus timer).
pub const T_WGSEC: i32 = 27;
/// One look at the window in front, a moment after it moved (`core_c4::look_now`).
pub const T_LOOK: i32 = 31;
/// 15-second safety rollback timer for live Store look previews (`WPARAM 0x5242` arms, `0x4B50` keeps).
pub const T_LOOK_ROLLBACK: i32 = 33;
/// One-shot work-area window refit after Side-by-Side `SHAppBarMessage(ABM_SETPOS)` commits on Explorer's thread.
pub const T_WA_REFIT: i32 = 32;
/// Maximize-button hover Snap Layouts dwell probe (only active in Full Shell mode; ~0% CPU outside top-right caption corner).
pub const T_SNAP_HOVER: i32 = 34;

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
pub const PILL_PAD: i32 = 4;
pub const GAP: i32 = 6;
pub const MARGIN_B: i32 = 8;
pub const RESERVE_GAP: i32 = 4;
pub const TOP_H: i32 = 40;
pub const TOP_M: i32 = 6;
pub const MODE_SEGMENTED: i32 = 0;
pub const MODE_DOCK: i32 = 1;
pub const MODE_CLASSIC: i32 = 2;
/// A slim bar at the top with Start and the tray, and a dock with the apps at the bottom.
pub const MODE_SPLIT: i32 = 3;
pub const MAXW: i32 = 24;
pub const MAXAPPS: i32 = 48;
pub const NET_NONE: i32 = 0;
pub const NET_WIFI: i32 = 1;
pub const NET_ETH: i32 = 2;
pub const NET_BOTH: i32 = 3;
pub const W12_KBSIG: usize = 0x5731_3253;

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
pub const MAXITEMS: i32 = 96;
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

// ---- Panels and ids of their elements ----
pub const PAN_MARGIN: i32 = 24;
pub const PAN_RADIUS: i32 = 24;
pub const PAN_RISE: i32 = 14;
pub const PAN_EDGE: i32 = 12;
pub const PAN_GAP: i32 = 8;
pub const PAN_MAXHIT: i32 = 512;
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
pub const PAN_ID_WIFI_SET: i32 = 300;
pub const PAN_ID_WIFI_ROW: i32 = 301;
pub const PAN_ID_WIFI_TOG: i32 = 302;
pub const PAN_ID_WIFI_SCAN: i32 = 303;
pub const PAN_ID_WIFI_DISC: i32 = 304;
pub const PAN_ID_WIFI_PERM: i32 = 305;
pub const PAN_ID_WIFI_MORE: i32 = 306;
pub const PAN_ID_WIFI_LOGIN: i32 = 307;
pub const PAN_ID_ETH_ROW: i32 = 308;
pub const PAN_ID_WIFI_NET: i32 = 310;
pub const PAN_ID_BATT_SAVER: i32 = 400;
pub const PAN_ID_BATT_SET: i32 = 401;
pub const PAN_ID_BATT_MORE: i32 = 402;
pub const PAN_ID_BATT_MODE: i32 = 403;
pub const PAN_ID_BATT_THRESH: i32 = 406;
pub const PAN_ID_CAL_PREV: i32 = 500;
pub const PAN_ID_CAL_NEXT: i32 = 501;
pub const PAN_ID_CAL_TODAY: i32 = 502;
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

// ---- Notch, tasks, snapping, file search, NectarLink ----
pub const NT_TOP: i32 = 10;
pub const NT_ANIM_MS: i32 = 180;
pub const NT_GROW_MS: i32 = 260;
pub const NT_HOTKEY: i32 = 0x4E54;
pub const NT_MAXHIT: i32 = 160;
pub const TK_SW_STEP: i32 = 1;
pub const TK_SW_COMMIT: i32 = 2;
pub const TK_SW_CANCEL: i32 = 3;
pub const TK_TASKVIEW: i32 = 4;
pub const TK_DESK_GO: i32 = 5;
pub const TK_DESK_NEW: i32 = 6;
pub const TK_DESK_CLOSE: i32 = 7;
pub const TK_MOVE_WIN: i32 = 8;
pub const TK_GEST_UP: i32 = 9;
pub const TK_GEST_DOWN: i32 = 10;
pub const TK_VD_MOVE_TO: i32 = 11;
pub const TK_COUNT: i32 = 12;
pub const TKT_SWSHOW: i32 = 1;
pub const TKT_FOCUS: i32 = 2;
pub const TKT_HUD: i32 = 3;
pub const TKT_TVREBUILD: i32 = 4;
pub const VD_MAX: i32 = 9;
pub const VD_WINS: i32 = 256;
pub const SNL_LEFT: i32 = 1;
pub const SNL_RIGHT: i32 = 2;
pub const SNL_TOP: i32 = 3;
pub const SNL_BOTTOM: i32 = 4;
pub const SNL_TL: i32 = 5;
pub const SNL_TR: i32 = 6;
pub const SNL_BL: i32 = 7;
pub const SNL_BR: i32 = 8;
pub const SNL_L3: i32 = 9;
pub const SNL_C3: i32 = 10;
pub const SNL_R3: i32 = 11;
pub const SNL_L23: i32 = 12;
pub const SNL_R23: i32 = 13;
pub const SNL_MAX: i32 = 14;
pub const FS_MAXHITS: i32 = 20;
pub const FS_PATH: i32 = 1024;
pub const NL_API_IDLE: i32 = 0;
pub const NL_API_LOADING: i32 = 1;
pub const NL_API_READY: i32 = 2;
pub const NL_API_NO_TOKEN: i32 = 3;
pub const NL_API_AUTH: i32 = 4;
pub const NL_API_ERROR: i32 = 5;
pub const NL_API_BAD_DATA: i32 = 6;

// ---- Other constants ----
pub const NOTE_APP: &str = "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
pub const NOTE_T1: &str = "Create new note";
pub const NOTE_T2: &str = "Notepad";
pub const PK_AUMID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};
pub const PK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
pub const QS_ON_INK: D2D1_COLOR_F = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };

// ---- Windows, screen, settings ----
// What worker threads or hooks also read is in atomic wrappers.
pub static HI: crate::sync::AtomicHandle<HINSTANCE> = crate::sync::AtomicHandle::null();
pub static MSG: crate::sync::AtomicHandle<HWND> = crate::sync::AtomicHandle::null();
pub static TIP: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static WM_SHELLHOOK: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static WM_TASKBARCREATED: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
/// The registered message "AetherRS.SettingsChanged" from aethersettings.exe: read settings.ini again.
pub static WM_AETHER_SETTINGS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static DPI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(96));
pub static DIR: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static INI: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static APPS_TXT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(MODE_SEGMENTED));
pub static SMALL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] barpos=1`: the taskbar is at the top of the screen.
pub static BAR_TOP: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `barpos=2` / `3`: it stands at the left (1) or right (2) side; 0 = neither.
pub static BAR_SIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barstat=1`, `barweather=1`, `taskview=0`, `iconsleft=1`: what is on the taskbar and where it begins.
pub static BAR_STAT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BAR_WEATHER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BAR_TASKVIEW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] barorder`: what is on the taskbar from left to right, and which parts are switched on (`bar_plan`).
pub static BAR_ORDER: SyncCell<RefCell<Vec<crate::bar_plan::Part>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static BAR_ON: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
/// `[shell] barcorners`: how round the ends of a floating taskbar are. 0 = square, 100 = half circles.
pub static BAR_ROUND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(crate::bar_plan::ROUND));
/// `[shell] bar2`: the second taskbar. 0 off, 1 top, 2 left, 3 right, 4 bottom.
pub static BAR2: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barsize`, `bariconsize`, `barlen`, `baralign`: thickness, base icon size, length in percent, and the side it is on.
pub static BAR_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] bariconsize`: independent Dock/taskbar base icon size percentage (70..=150, default 100).
pub static BAR_ICON_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] topsize`: height of the bar at the top in percent, when there is a dock below.
pub static TOP_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] segspace`: room between the groups of the segmented taskbar. `[shell] barspace`: more room for each thing on
/// every taskbar. Both in units of 1/96 inch.
pub static SEG_SPACE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static BAR_SPACE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] notchcorners`: of the rectangular notch, in DIP. `notchaccent`: its own accent color, `u32::MAX` = as everywhere.
pub static NOTCH_CORNERS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static NOTCH_ACCENT: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
pub static BAR_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static BAR_ALIGN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] allscreens`: the taskbar is on every screen (mirror.rs).
pub static ALL_SCREENS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] barstart`: what Start shows, 0 = four panes, 1 = the logo of AetherRS, 2 = a picture of the user.
pub static BAR_START: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barstartpic`: another number with every picture that is chosen.
pub static BAR_START_PIC: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ICONS_LEFT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] applabels=1`: running apps show their name next to the icon.
/// `[shell] barzoom`: 0 = Disabled, 1 = Subtle (single icon, fixed dock length), 2 = Full (macOS-style).
pub static BAR_ZOOM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// `[shell] barzoom_max`: peak icon scale percentage (115..=200; default 160 for Full, clamped to <=145 for Subtle).
pub static BAR_ZOOM_MAX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(160));
/// `[shell] barzoom_radius`: neighbor influence radius in tenths of a slot (15..=40 => 1.5..=4.0 slots, default 26).
pub static BAR_ZOOM_RADIUS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(26));
/// `[shell] barzoom_curve`: 0 = Smooth (raised cosine), 1 = Gaussian, 2 = Linear.
pub static BAR_ZOOM_CURVE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barzoom_speed`: transition speed percentage (50..=200, default 100).
pub static BAR_ZOOM_SPEED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] barzoom_lift`: upward vertical lift in DIP at peak magnification (0..=24, default 10).
pub static BAR_ZOOM_LIFT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(10));
/// `[shell] barzoom_neighbor`: neighbor scaling strength in Full mode (20..=100%, default 100).
pub static BAR_ZOOM_NEIGHBOR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] barzoom_len`: 0 = Fixed Dock Length, 1 = Dynamic Dock Length (default 1 in Full mode).
pub static BAR_ZOOM_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// `[shell] barzoom_sens`: hover cursor tracking sensitivity percentage (50..=150, default 100).
pub static BAR_ZOOM_SENS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] topbarhide`: independent Top Bar visibility mode in `Top bar and dock` (0=Always, 1=AutoHide, 2=Dodge, 3=WindowsCanCover).
pub static BAR_HIDE_TOP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barhidedelay`: hide delay in ms for main taskbar / Dock (100..=2000, default 500).
pub static BAR_HIDE_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(500));
/// `[shell] topbarhidedelay`: hide delay in ms for Top Bar in `Top bar and dock` (100..=2000, default 500).
pub static TOP_BAR_HIDE_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(500));
/// `[shell] barshowdelay`: edge-reveal show delay in ms for main taskbar / Dock (0..=1000, default 0).
pub static BAR_SHOW_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// `[shell] topbarshowdelay`: edge-reveal show delay in ms for Top Bar in `Top bar and dock` (0..=1000, default 0).
pub static TOP_BAR_SHOW_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// `[shell] baredge`: enable 2px screen-edge reveal strip for main taskbar / Dock (default true).
pub static BAR_EDGE_ACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] topbaredge`: enable 2px top-edge reveal strip for Top Bar in `Top bar and dock` (default true).
pub static TOP_BAR_EDGE_ACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static APP_LABELS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static WIDGETS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static WIN_KEY: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(true);
pub static GLASS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static DESK_LAYER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static NOTCH_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// [shell] alttab / alttabanim: Alt+Tab style and opening transition (`switcher_logic`).
pub static ALT_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ALT_ANIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// [shell] notchhold: ms the pointer must rest on the top edge before the notch opens; 0 = never (Win+Alt+N only).
pub static NOTCH_HOLD: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(500));
pub static NOTCH_HUD: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchlive: the media view stays while something plays
pub static NOTCH_LIVE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
// [shell] notchalways: 1 = the notch always shows as a thin line at the top center edge; 0 = it hides (default).
pub static NOTCH_ALWAYS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchlyrics: 1 = a synchronized line of the lyrics (LRCLIB) instead of the artist (on by default).
pub static NOTCH_LYRICS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
// [shell] notchmedtemp: 1 = media only appears for a while (3 s on a new song or play/pause); 0 = it stays while
// something plays (default).
pub static NOTCH_MEDIA_TEMP: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchcompact: 1 = small media view (cover + bar, no title). Default 0: title, artist and controls are shown
// while something plays.
pub static NOTCH_COMPACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Notch appearance: 0=Default(theme), 1=Transparent, 2=Solid, 3=Accent, 4=Custom color.
/// `[shell] notchshape`: 0 = an island below the edge, 1 = hangs from the edge as on a laptop, 2 = the same with nearly
/// square corners.
pub static NOTCH_SHAPE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] notchsize` in percent.
pub static NOTCH_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(90));
/// `[shell] notchnote`: the line for a quick note on the main page.
pub static NOTCH_NOTE_ROW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// Pages of the open notch and cards of its main page: those that are shown, in their order (names of `notch::PAGES`
/// and `notch::CARDS`, by place).
pub static NOTCH_PAGES: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static NOTCH_CARDS: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static NOTCH_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Notch opacity percentage (20..=100).
pub static NOTCH_OPACITY: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(84));
/// Notch custom RGB color (0xRRGGBB).
pub static NOTCH_COLOR: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0x141828));
/// Notch Visual Editor geometry & styling controls.
pub static NOTCH_WIDTH: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_HEIGHT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ALIGN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0)); // 0=Center, 1=Left, 2=Right
pub static NOTCH_TOP_OFFSET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static NOTCH_PAD: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(12));
pub static NOTCH_GAP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(10));
pub static NOTCH_BORDER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1)); // 0=Off, 1=Subtle, 2=Accent
pub static NOTCH_SHADOW: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ANIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0)); // 0=Spring, 1=Smooth, 2=Fast, 3=None
pub static NOTCH_FONT_SCALE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ICON_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static NOTCH_PAGE_NAMES: SyncCell<RefCell<std::collections::BTreeMap<String, String>>> =
    SyncCell::new(RefCell::new(std::collections::BTreeMap::new()));
pub static NOTCH_MAIN_PAGE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static NOTCH_CUSTOM_CARDS: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Uniform fallback icon frame for apps not in the active icon pack (0=Off, 1=Soft squircle, 2=Rounded tile, 3=Circle).
pub static ICON_FRAME: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Taskbar transparency mode: 0=Auto(Mica / Live with Wallpaper Engine), 1=Live Screen Transparent, 2=Static Wallpaper Mica, 3=Solid.
pub static TB_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Taskbar battery icon style: 0 = Classic + %, 1 = Number inside, 2 = Icon only.
pub static BAT_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Taskbar opacity percentage (0..=100).
pub static TB_OPACITY: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(70));
/// Taskbar color mode: 0=Adaptive (wallpaper tint), 1=Neutral theme, 2=Custom solid color.
pub static TB_COLOR_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Taskbar custom RGB color (0xRRGGBB).
pub static TB_CUSTOM_COLOR: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0x12162E));
// The notch during full screen: [shell] notchfsvideo / notchfsgame. 0 = hidden (do not disturb), 1 = notifications &
// status (volume, brightness, battery), 2 = also media and the pointer zone.
pub static NOTCH_FS_VIDEO: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(1));
pub static NOTCH_FS_GAME: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(1));
// The full-screen window in front: 0 = none, 1 = video (browser/player), 2 = game or anything else.
pub static FS_KIND: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
pub static SHELL_MODE: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub static FILES_OWN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static THEME_PREF: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
pub static ORIG_AUTO_HIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static LIGHT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static GLASS_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MICA_FULLSCREEN_SNAPSHOT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

// ---- Global C1: Direct2D, DirectWrite, WIC, GDI (COM: RefCell<Option<T>>) ----
pub static D2D: SyncCell<RefCell<Option<ID2D1Factory>>> = SyncCell::new(RefCell::new(None));
pub static DW: SyncCell<RefCell<Option<IDWriteFactory>>> = SyncCell::new(RefCell::new(None));
pub static WIC: SyncCell<RefCell<Option<IWICImagingFactory>>> = SyncCell::new(RefCell::new(None));
pub static RT: SyncCell<RefCell<Option<ID2D1DCRenderTarget>>> = SyncCell::new(RefCell::new(None));
pub static BR: SyncCell<RefCell<Option<ID2D1SolidColorBrush>>> = SyncCell::new(RefCell::new(None));
pub static BR2: SyncCell<RefCell<Option<ID2D1SolidColorBrush>>> = SyncCell::new(RefCell::new(None));
pub static START_BRUSH: SyncCell<RefCell<Option<ID2D1LinearGradientBrush>>> = SyncCell::new(RefCell::new(None));
pub static RT_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
pub static TF_TITLE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SUB: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_TRAY: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_SM: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_MD: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_BIG: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_LG: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_HUGE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_TZ: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_H: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_B: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_BS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_S: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_XS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_PCT: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SSC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_XSC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_MEDC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_T2: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
// Text formats and gradient stops.
pub static TF_CLOCK: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_DATE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_MED: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static START_STOPS: SyncCell<RefCell<Option<windows::Win32::Graphics::Direct2D::ID2D1GradientStopCollection>>> =
    SyncCell::new(RefCell::new(None));
pub static MEMDC: SyncCell<Cell<HDC>> = SyncCell::new(Cell::new(HDC(std::ptr::null_mut())));

// ---- Programs, network, battery, time ----
pub static NWC: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static DEV_ENUM: SyncCell<RefCell<Option<IMMDeviceEnumerator>>> = SyncCell::new(RefCell::new(None));
pub static EP_VOL: SyncCell<RefCell<Option<IAudioEndpointVolume>>> = SyncCell::new(RefCell::new(None));
pub static VOL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static MUTE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static NET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NET_NONE));
/// NET_ETH is a constant (= 2), hence this name.
pub static NET_ETH_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static SSID: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_NAME: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_DESC: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_IP: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_SPEED: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static NET_NOTIFY: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));
pub static BAT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static CHARGING: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static HAS_BAT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Active laptop power-saving tier: 0 = AC / desktop, 1 = on battery, 2 = Windows Battery Saver or battery <= 20%.
pub static POWER_SAVER_TIER: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
/// `[shell] autopowersaver`: automatically soften animations & background polling on battery/Battery Saver (default on).
pub static AUTO_POWER_SAVER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// User's saved `[shell] animpreset` so automatic battery-saver overrides never clobber `settings.ini`.
pub static USER_ANIM_PRESET: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static TIME: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static TZ: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static TIME_TZ: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static DATE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static DATE_SHORT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
/// `[shell] clockfmt`: 0 = System (Windows), 1 = 24-hour, 2 = 12-hour.
pub static CLOCK_FMT: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
/// `[shell] clocksec`: true = show seconds in taskbar & desktop clock.
pub static CLOCK_SEC: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] clocktz`: 0 = Auto (Smart global), 1 = UTC offset, 2 = Hidden.
pub static CLOCK_TZ: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
/// `[shell] clockdate`: 0 = System (Windows locale), 1 = Short numeric, 2 = ISO (YYYY-MM-DD).
pub static CLOCK_DATE: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

// ---- Global C1: media (WinRT via crate windows::Media::Control) ----
pub static ART_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static MGR: SyncCell<RefCell<Option<GlobalSystemMediaTransportControlsSessionManager>>> =
    SyncCell::new(RefCell::new(None));
pub static SESS: SyncCell<RefCell<Option<GlobalSystemMediaTransportControlsSession>>> =
    SyncCell::new(RefCell::new(None));
pub static OP_MGR: SyncCell<RefCell<Option<IInspectable>>> = SyncCell::new(RefCell::new(None));
pub static OP_PROPS: SyncCell<RefCell<Option<IInspectable>>> = SyncCell::new(RefCell::new(None));
pub static OP_THUMB: SyncCell<RefCell<Option<IInspectable>>> = SyncCell::new(RefCell::new(None));
pub static MEDIA_FAILED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MEDIA_TICKS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static MEDIA_EV: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MEDIA_WANT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MGR_HOOKED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static TOK_SESSION: SyncCell<Cell<i64>> = SyncCell::new(Cell::new(0));

// ---- Pills, dragging, glass, glow ----
pub static NITEMS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static HOT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static TRACKING: SyncCell<Cell<[bool; MAXPILLS as usize]>> =
    SyncCell::new(Cell::new([false; MAXPILLS as usize]));
pub static FULLSCREEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Game mode: the front window is full screen. Written by the UI thread (`update_foreground`), read by the keyboard
/// hook's thread.
pub static GAME_FS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `[shell] gamehook` (only read): 1 = the hook stays during full screen but does very little, 0 = the hook is
/// removed during full screen (only outside shell mode; shell mode needs it for Alt+Tab and the Win key).
pub static GAME_HOOK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static FG_VALID: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static QUITTING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub static AB_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static FLY_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static FULLSCREEN_START_PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static POP_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static QUIET: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PANEL_OPEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DOCK_HX: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static DOCK_HPILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DOCK_MAG_GAIN: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
pub static DOCK_MAG_X: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static DOCK_MAG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static GLOW: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static FG_RECT: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
pub static WG_SCALE: SyncCell<Cell<[f32; MAX_WIDGET_SLOTS]>> = SyncCell::new(Cell::new([1.0; MAX_WIDGET_SLOTS]));
pub static WG_HOVER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static DRAG_CAND: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static DRAG_ITEM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static SETTLE_APP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static SETTLE_K: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
pub static ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BOUNCE_KEY: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static BOUNCE_START: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static USB_COUNT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static DESK_Z_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static MICA_PATH: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static MICA_FILE_SIZE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static MICA_FILE_WRITE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static GLOW_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));

// ---- Taskbar, tray, flyout, animation ----
pub static TRAY_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static TRAY_PID: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static NTI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static TRAY_HOST: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static FLY: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
// TRAY_LOST is in core_c3.
pub static DESK: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static ANIM_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static ANIM_FROM: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
pub static ANIM_TO: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
pub static ANIM_START: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

// ---- Shared by several modules ----
pub static CPU: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static SYS_TIMER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static WG_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static NL_API_STATE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NL_API_IDLE));
pub static PAN: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static START_CONTEXT_MENU_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PAN_N_HIT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static PAN_HOV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static PAN_DRAG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static QS_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static RAD_WIFI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// Used across threads, so an AtomicI32 and not a SyncCell.
pub static RAD_BUSY: AtomicI32 = AtomicI32::new(0);
pub static RAD_PEND_KIND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static RAD_PEND_ON: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static NT: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static NT_MSG: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static NT_MSG_WARN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static NT_MSG_GLYPH: SyncCell<Cell<u16>> = SyncCell::new(Cell::new(0));
pub static FS_GEN: crate::sync::AtomicI32Cell = crate::sync::AtomicI32Cell::new(0);
pub static FS_RUNNING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
pub static ST_ALL_APPS_MODE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static ST_HITS_Q: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_Q_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_NL_ICON_TRIED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static TK_MSG: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// AtomicI32, not SyncCell: used across threads.
pub static WALL_GEN: AtomicI32 = AtomicI32::new(0);
pub static VD_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static VD_COUNT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
pub static HUD: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static EXPLORER_ON_EXIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static WIN_KEY_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

// Enumerations.
pub const NT_IDLE: i32 = 0;
pub const NT_PEEK: i32 = 1;
pub const NT_HUD: i32 = 2;
pub const NT_OPEN: i32 = 3;
pub const HUD_VOL: i32 = 0;
pub const HUD_BRI: i32 = 1;
pub const HUD_MSG: i32 = 2;
/// A card for a Windows notification (notif_worker.rs → notch_notify).
pub const HUD_NOTIF: i32 = 3;
pub const NTT_HOME: i32 = 0;
pub const NTT_TIMER: i32 = 1;
pub const NTT_NOTES: i32 = 2;
pub const OV_NONE: i32 = 0;
pub const OV_SWITCH: i32 = 1;
pub const OV_TV: i32 = 2;
pub const MAXWC: i32 = 128;
pub const G_NOTE: i32 = 0;
pub const G_LEFT: i32 = 1;
pub const G_CENTER: i32 = 2;
pub const G_RIGHT: i32 = 3;
pub const G_RUN: i32 = 4;
pub const G_TRAY: i32 = 5;
pub const G_COUNT: i32 = 6;
/// Things on the second taskbar, and its window.
pub const G_SECOND: i32 = 6;
/// The left end of the upper bar in "Top bar and dock".
pub const G_TITLE: i32 = 7;
pub const P_SECOND: i32 = 3;

