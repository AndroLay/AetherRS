//! The state of the file manager.
//! Functions live in app.rs, bar.rs, search_ui.rs. fm_logic types from P3, W12FxView from model.rs.
//! Names in this file are used by F2 and F3. Do not rename without coordination.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, MAX_PATH};
use windows::Win32::Graphics::Gdi::{HBRUSH, HFONT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::IExplorerBrowser;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::files::model::W12FxView;
use crate::fm_logic::{W12FmPalette, W12FmSort, W12Hist, W12Tabs, W12FC_COUNT, W12FM_MAXTABS};
use crate::sync::SyncCell;


/// kClassFrame. Use with to_wide_z when calling Win32.
pub const CLASS_FRAME: &str = "AetherRSFiles";
/// kClassMsg.
pub const CLASS_MSG: &str = "AetherRSFilesMsg";
/// kMutexName.
pub const MUTEX_NAME: &str = "AetherRSFilesSingleInstance";
/// kHomeAddress.
pub const HOME_ADDRESS: &str = "shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}";
/// kCopyTag (ULONG_PTR, mapped to usize).
pub const COPY_TAG: usize = 0x5731_4631;

pub const FM_MAX_WINDOWS: usize = 16;
pub const FM_TABH_DIP: i32 = 40;
pub const FM_NAVH_DIP: i32 = 48;
pub const FM_CMDH_DIP: i32 = 44;
/// Height of the bottom status bar (chrome.rs).
pub const FM_STATH_DIP: i32 = 32;
pub const FM_HISTMAX: usize = 50;

// PIDL alias. Not in the windows 0.61.3 crate (shtypes.h). Its base type is ITEMIDLIST.
#[allow(non_camel_case_types)]
pub type PIDLIST_ABSOLUTE = *mut ITEMIDLIST;
#[allow(non_camel_case_types)]
pub type PCIDLIST_ABSOLUTE = *const ITEMIDLIST;
#[allow(non_camel_case_types)]
pub type LPITEMIDLIST = *mut ITEMIDLIST;


/// One tab = one IExplorerBrowser. `eb` holds the COM reference. Drop releases it (replaces Release).
pub struct FmTab {
    pub eb: Option<IExplorerBrowser>,
    pub cookie: u32,
    pub title: [u16; 128],
    /// Active folder (CoTaskMemAlloc).
    pub cur: PIDLIST_ABSOLUTE,
    /// Item selected after navigating to the parent (/select,).
    pub pending: LPITEMIDLIST,
    /// Attempts left to select `pending`: a big folder lists its files after navigation has finished.
    pub pending_try: u8,
    pub hist: W12Hist,
    pub hpidl: [PIDLIST_ABSOLUTE; FM_HISTMAX],
    pub hist_pending: bool,
    pub hist_from: i32,
    pub sort: W12FmSort,
    /// The tab currently shows search results (cur stays the original folder).
    pub searching: bool,
    /// Small icon index in the system image list (-1 when not set yet).
    pub icon: i32,
    /// Folder view state when opened (viewstate.rs); saved on leaving only if it changed.
    pub vs_init: String,
    /// Saved state for the destination folder, applied in OnViewCreated.
    pub vs_pending: Option<String>,
    /// Name column widened so the Details columns fill the view width: last width set and the extra added.
    pub fill_w: i32,
    pub fill_extra: i32,
    /// Dolphin-style filter text (filter.rs), shared with this tab's ExplorerBrowser site.
    pub filter: crate::files::filter::FilterText,
}


pub const FM_HIT_NONE: i32 = 0;
pub const FM_HIT_TAB: i32 = 1;
pub const FM_HIT_TABCLOSE: i32 = 2;
pub const FM_HIT_PLUS: i32 = 3;
pub const FM_HIT_NAV: i32 = 4;
pub const FM_HIT_CMD: i32 = 5;
/// Breadcrumb segments, empty address area (enters typing mode), view buttons in the status bar.
pub const FM_HIT_CRUMB: i32 = 6;
pub const FM_HIT_ADDR: i32 = 7;
pub const FM_HIT_VIEWBTN: i32 = 8;
pub const FM_HIT_SPLIT: i32 = 9;
pub const FM_HIT_TERMBTN: i32 = 10;
pub const FM_HIT_CHEV: i32 = 11;
/// Icon size zoom slider in the status bar (viewopts.rs).
pub const FM_HIT_ZOOM: i32 = 12;
/// Magnifier in the search box (filter menu).
pub const FM_HIT_FIND: i32 = 13;
pub const FM_TERMH_DIP: i32 = 220;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FmHit {
    pub kind: i32,
    pub index: i32,
}


#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FmTabDragPhase {
    Reorder,
    Detached,
}

#[derive(Clone, Copy)]
pub struct FmTabDrag {
    pub phase: FmTabDragPhase,
    pub grab_x: i32,
    pub grab_y: i32,
    pub win_grab_x: i32,
    pub cursor_x: i32,
    pub start_x: i32,
    pub start_y: i32,
    pub moved: bool,
    pub guard_until: std::time::Instant,
}

#[derive(Clone, Copy)]
pub enum FmMouseAction {
    None,
    LiveDetach { idx: i32, grab_x: i32, grab_y: i32, sx: i32, sy: i32 },
    LiveAttach { idx: i32, target: HWND, grab_x: i32, grab_y: i32, sx: i32, sy: i32 },
}

pub struct FmWin {
    pub h: HWND,
    pub addr: HWND,
    pub search: HWND,
    pub tabs: W12Tabs,
    pub tab: [FmTab; W12FM_MAXTABS],
    pub status: [u16; 256],
    pub status_error: bool,
    /// Bar tooltip.
    pub tip: HWND,
    /// Active theme colors.
    pub pal: W12FmPalette,
    pub dark: bool,
    pub accent: COLORREF,
    /// Edit box background.
    pub edit_brush: HBRUSH,
    /// Cursor highlight and pressed button.
    pub hot: FmHit,
    pub press: FmHit,
    /// A tab is being dragged (3-phase Zen/Chrome live drag state).
    pub dragging: bool,
    pub drag_tab: i32,
    pub tab_drag: Option<FmTabDrag>,
    pub tab_slide: [f32; W12FM_MAXTABS],
    pub tab_slide_tick: std::time::Instant,
    pub tab_anim_on: bool,
    /// TrackMouseEvent(TME_LEAVE) is active.
    pub tracking: bool,
    /// The active view has selected items.
    pub has_sel: bool,
    /// Last search number. Results with another number are discarded.
    pub search_gen: u32,
    /// Edit box UI font (Segoe UI 9 pt), deleted when the window is destroyed.
    pub font: HFONT,
    /// System small icon image list (owned by the system, never destroyed).
    pub himl: isize,
    /// The address box is in typing mode (EDIT shown, breadcrumb hidden).
    pub editing: bool,
    /// Breadcrumb segments of the active folder (root to folder) and their boxes when drawn.
    pub crumbs: Vec<Vec<u16>>,
    pub crumb_rects: Vec<(i32, windows::Win32::Foundation::RECT)>,
    /// Item count, selected items, and Details mode for the status bar.
    pub n_items: i32,
    pub n_sel: i32,
    pub details: bool,
    /// Current IFolderView2 view mode (`FVM_*`) and logical icon size so top toolbar View icon updates dynamically.
    pub view_mode: i32,
    pub view_icon_sz: i32,
    /// Optional synced Tags dropdown pill on top command bar (controlled by `[files] tags_bar`).
    pub tags_bar: bool,
    /// F4 terminal panel (null when not opened yet), visible or not, height in DIP.
    pub term: HWND,
    pub term_on: bool,
    pub term_h: i32,
    /// The terminal panel splitter is being dragged.
    pub split_drag: bool,
    /// Breadcrumb chevrons (segment index, box) for the subfolder dropdown.
    pub chev_rects: Vec<(i32, windows::Win32::Foundation::RECT)>,
    /// Split view (split.rs): left and right tab ids, (-1, -1) when off.
    pub split: (i32, i32),
    /// Dolphin-style file operations (ops.rs): batch rename, selection size.
    pub ops: crate::files::ops::OpsState,
    /// Native Dolphin-style left sidebar (Places + Disks with thin usage bars) & user-resized width (DIP).
    pub sidebar: HWND,
    pub sidebar_w: i32,
    /// Laid-out sidebar and details pane widths in pixels (0 = hidden), set by fm_layout.
    pub side_px: i32,
    pub det_px: i32,
    /// Native right-side Details & Live Preview pane & user-resized width (DIP).
    pub details_pane: HWND,
    pub details_w: i32,
}

// ---- open windows ----

/// Shared FmWin slots owned via `Rc<RefCell<FmWin>>` to prevent mutable-reference aliasing
/// during synchronous COM callbacks (`IExplorerBrowserEvents`) or Win32 message reentrancy.
pub static WINS: SyncCell<RefCell<Vec<(HWND, std::rc::Rc<std::cell::RefCell<FmWin>>)>>> =
    SyncCell::new(RefCell::new(Vec::new()));

/// Deferred COM navigation completion when `OnNavigationComplete` fires while `FmWin` is borrowed.
pub const MSG_NAV_COMPLETE: u32 = WM_APP + 21;
/// Deferred COM navigation failure when `OnNavigationFailed` fires while `FmWin` is borrowed.
pub const MSG_NAV_FAILED: u32 = WM_APP + 22;
/// Open the selected folder in this window (while a file is chosen for another app).
pub const MSG_ENTER_FOLDER: u32 = WM_APP + 23;


/// FM_TIMER_SEL: selection status sync timer id (300 ms). usize type to match nIDEvent.
pub const FM_TIMER_SEL: usize = 1;
/// One-shot repaint after a WM_PAINT that arrived while the window state was in use.
pub const FM_TIMER_REPAINT: usize = 0xCB1;
/// Smooth (~120 ms) neighbor tab slide animation timer (stopped automatically when settled).
pub const FM_TIMER_TAB_ANIM: usize = 0xCB2;
/// FM_TOOL_ID: tooltip tool id (one tool for the whole client). usize type to match TTTOOLINFOW.uId.
pub const FM_TOOL_ID: usize = 1;

pub const CMD_DIP: [i32; W12FC_COUNT] = [96, 64, 64, 64, 88, 64, 88, 96];
pub const CMD_LABEL: [&str; W12FC_COUNT] = [
    "New",
    "Cut",
    "Copy",
    "Paste",
    "Rename",
    "Delete",
    "Sort",
    "View",
];
pub const CMD_TIP: [&str; W12FC_COUNT] = [
    "Create a new folder",
    "Cut (Ctrl+X)",
    "Copy (Ctrl+C)",
    "Paste (Ctrl+V)",
    "Rename (F2)",
    "Delete (Del)",
    "Sort by column",
    "Change the view",
];
pub const NAV_TIP: [&str; 4] = ["Back", "Forward", "Up to parent folder", "Refresh"];
pub const SORT_LABEL: [&str; 4] = ["Name", "Date modified", "Size", "Type"];
pub const VIEW_LABEL: [&str; 5] = ["Details", "List", "Medium icons", "Large icons", "Tiles"];

/// Bar geometry in pixels for the window's current DPI (in sync with FmLayout).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FmGeo {
    pub tab_h: i32,
    pub nav_top: i32,
    pub nav_h: i32,
    pub cmd_top: i32,
    pub cmd_h: i32,
    pub plus_w: i32,
    pub nav_btn_w: i32,
    pub close_size: i32,
    pub close_pad: i32,
    pub pad: i32,
}


/// kMsgSearchDone: WM_APP + 0x31. Finished search results are sent to the UI thread.
pub const MSG_SEARCH_DONE: u32 = WM_APP + 0x31;
pub const FM_SEARCH_SCAN: usize = 4000;
pub const FM_SEARCH_MAX: usize = 500;
pub const FM_SEARCH_QUERY: usize = 256;
pub const FM_SEARCH_PATH: usize = 1024;

/// g_fxCs. Replaces CRITICAL_SECTION (the Win32_System_Kernel feature is now enabled in Cargo.toml; still uses std Mutex).
/// All access to FX_VIEW, FX_OPEN, and FX_PATH must happen under `FX_CS.lock()`.
pub static FX_CS: Mutex<()> = Mutex::new(());
/// The open file index; empty at first.
pub static FX_VIEW: SyncCell<RefCell<W12FxView>> = SyncCell::new(RefCell::new(W12FxView {
    file: HANDLE(std::ptr::null_mut()),
    map: HANDLE(std::ptr::null_mut()),
    h: std::ptr::null(),
    e: std::ptr::null(),
    pool: std::ptr::null(),
}));
/// g_fxOpen.
pub static FX_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// g_fxPath (MAX_PATH wchar).
pub static FX_PATH: SyncCell<RefCell<[u16; MAX_PATH as usize]>> =
    SyncCell::new(RefCell::new([0u16; MAX_PATH as usize]));


/// FmSearchJob: handed to the worker thread.
#[derive(Clone, Copy)]
pub struct FmSearchJob {
    pub hwnd: HWND,
    pub gen: u32,
    pub tab_id: i32,
    /// Query text.
    pub query: [u16; FM_SEARCH_QUERY],
    /// Tab folder path when Enter was pressed. Empty = no filter.
    pub folder: [u16; MAX_PATH as usize],
}

/// FmSearchResult: results sent as PIDLs. Each entry is CoTaskMemAlloc'd.
/// Deviation: the C field `n` is removed. The count equals `pidl.len()`.
pub struct FmSearchResult {
    pub gen: u32,
    pub tab_id: i32,
    pub indexed: bool,
    /// The results' PIDLs (at most FM_SEARCH_MAX, n = how many).
    pub pidl: Vec<PCIDLIST_ABSOLUTE>,
}

/// Convert a shell PIDL to a filesystem path with full long-path (>260 char) support via `SHGetPathFromIDListEx` (P0.3).
pub(crate) fn pidl_to_path(pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> Option<String> {
    if pidl.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 4096];
    // SAFETY: valid PIDL and 4096-wchar buffer.
    let ok = unsafe {
        windows::Win32::UI::Shell::SHGetPathFromIDListEx(
            pidl,
            &mut buf,
            windows::Win32::UI::Shell::GPFIDL_DEFAULT,
        )
    };
    if !ok.as_bool() || buf[0] == 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}
