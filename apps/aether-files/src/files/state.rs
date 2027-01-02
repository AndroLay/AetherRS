//! The state of the file manager.
//! `nav`, `view`, and the parts of the window each have a file or folder of their own. The types of the lists are in `aether_index::fm_logic`.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::{HBRUSH, HFONT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::IExplorerBrowser;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::fm_logic::{W12FmPalette, W12FmSort, W12Hist, W12Tabs, W12FM_MAXTABS};
use crate::sync::SyncCell;

/// kClassFrame. Use with to_wide_z when calling Win32.
pub const CLASS_FRAME: &str = "AetherRSFiles";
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
    /// Folder view state when opened (view/memory.rs); saved on leaving only if it changed.
    pub vs_init: String,
    /// Saved state for the destination folder, applied in OnViewCreated.
    pub vs_pending: Option<String>,
    /// Name column widened so the Details columns fill the view width: last width set and the extra added.
    pub fill_w: i32,
    pub fill_extra: i32,
    /// Dolphin-style filter text (view/filter.rs), shared with this tab's ExplorerBrowser site.
    pub filter: FilterText,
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
/// Icon size zoom slider in the status bar (view/options.rs).
pub const FM_HIT_ZOOM: i32 = 12;
/// Magnifier in the search box (filter menu).
pub const FM_HIT_FIND: i32 = 13;
pub const FM_TERMH_DIP: i32 = 220;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FmHit {
    pub kind: i32,
    pub index: i32,
}

/// 3-phase direct-manipulation tab drag state shared via `aether-ui::tab_strip`.
pub use aether_ui::tab_strip::{
    TabDragPhase as FmTabDragPhase, TabDragState as FmTabDrag, TabStripConfig,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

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
    /// Split view (nav/split.rs): left and right tab ids, (-1, -1) when off.
    pub split: (i32, i32),
    /// Dolphin-style file operations (ops): batch rename, selection size.
    pub ops: OpsState,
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

pub const NAV_TIP: [&str; 4] = [
    "Back (Alt+Left)",
    "Forward (Alt+Right)",
    "Up to parent folder (Alt+Up)",
    "Refresh (F5)",
];
pub const SORT_LABEL: [&str; 4] = ["Name", "Date modified", "Size", "Type"];

/// kMsgSearchDone: WM_APP + 0x31. Finished search results are sent to the UI thread.
pub const MSG_SEARCH_DONE: u32 = WM_APP + 0x31;
pub const FM_SEARCH_PATH: usize = 1024;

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

/// Per-tab site state shared with the ExplorerBrowser site object: the filter text and
/// "hide the navigation tree" (second pane of the split view, nav/split.rs).
pub struct SiteState {
    pub(crate) text: Mutex<String>,
    pub no_nav: AtomicBool,
    /// The tab is showing the flat view (search/flat.rs) / navigation to it is in progress.
    pub flat: AtomicBool,
    pub flat_pending: AtomicBool,
    /// Folder the results came from, and the search text (empty for the flat view).
    pub root: Mutex<String>,
    pub query: Mutex<String>,
    /// View state kept when the same folder is reloaded (reload).
    pub(crate) keep: Mutex<Option<String>>,
}

pub type FilterText = Arc<SiteState>;

/// Per-window operation state.
#[derive(Default)]
pub struct OpsState {
    /// Address box input waiting for Enter (batch rename / tags).
    pub(crate) prompt: Option<Prompt>,
    /// Fingerprint of the last selection (so the size is not recomputed without a change).
    pub(crate) sel_key: u64,
    /// (bytes, finished?, files, folders) for the current selection.
    pub sel_size: Option<(u64, bool, u64, u64)>,
    /// Largest file in a multi-file selection (`71-11` / `B6`).
    pub sel_largest: Option<(String, u64)>,
    /// Rating/tags of the single selected file (props.rs).
    pub(crate) meta: Option<String>,
    /// (folder, time, text) of the last drive free space.
    pub(crate) free: Option<(String, Instant, Option<String>)>,
    /// Window placement before full screen (F11, view/options.rs).
    pub full: Option<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>,
}

/// Address box input waiting for Enter.
pub(crate) enum Prompt {
    Rename(Vec<PathBuf>),
    Tags(Vec<PathBuf>),
}

/// A sidebar row as seen by drag and drop and the right-click menu.
pub(crate) struct Node {
    pub index: i32,
    pub label: String,
    pub path: Option<String>,
    pub pidl: Option<Vec<u8>>,
    pub has_children: bool,
    pub expanded: bool,
    pub removable: bool,
    pub is_pc: bool,
    pub is_network: bool,
}
