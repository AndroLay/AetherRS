// AetherRS Desktop Widgets Host (`widgets.rs`).
//
// Powered by the zero-dependency `aether-widget-sdk` crate:
// - Hosts the native widgets listed in `BUILTIN_WIDGETS`,
//   plus unlimited external community widgets published over `\\.\pipe\aether-widgets`.
// - Lazily creates Win32 layered HWNDs only for enabled widgets (disabled widgets consume 0 HWNDs & 0 RAM).
// - Renders declarative `WidgetNode` trees natively in Direct2D with per-widget surface, opacity,
//   corner radius, border, and custom/wallpaper-adaptive accent customization.
// - Automatically pauses system sampling when covered by a foreground window (~0% idle CPU).

use super::prelude::*;
use aether_widget_sdk::{
    ActionItem, BoardConfig, LayoutPreset, Rect as SdkRect, RingMetric, WidgetBoard, WidgetCorners,
    WidgetEnvelope, WidgetNode, WidgetSize, WidgetSpec, WidgetStyle, WidgetSurface, NO_POS,
    PIPE_NAME,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Globalization::{GetDateFormatEx, ENUM_DATE_FORMATS_FLAGS};
use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};

/// Sentinel for an unsaved widget position.
pub const WG_NOPOS: i32 = NO_POS;

/// Built-in widget catalog metadata.
pub struct BuiltinWidgetDef {
    pub id: &'static str,
    pub label: &'static str,
    pub default_enabled: bool,
    pub size: WidgetSize,
    pub cat: Cat,
    pub glyph: u16,
    pub desc: &'static str,
}

/// Gallery sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Clock,
    Calendar,
    System,
    Work,
    Media,
    World,
}

pub const BUILTIN_WIDGETS: &[BuiltinWidgetDef] = &[
    BuiltinWidgetDef { id: "clock", label: "Digital Clock", default_enabled: false, size: WidgetSize::Custom(300, 142), cat: Cat::Clock, glyph: 0xE823, desc: "Time, date and time zone" },
    BuiltinWidgetDef { id: "flipclock", label: "Flip Clock", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Clock, glyph: 0xE823, desc: "Split-flap clock with optional seconds" },
    BuiltinWidgetDef { id: "analog", label: "Analog Clock", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Clock, glyph: 0xE917, desc: "A clock face with a second hand" },
    BuiltinWidgetDef { id: "worldclock", label: "World Clocks", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Clock, glyph: 0xE909, desc: "Four cities at a glance" },
    BuiltinWidgetDef { id: "timer", label: "Focus Timer", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Clock, glyph: 0xE916, desc: "Start and pause a focus session" },
    BuiltinWidgetDef { id: "calendar", label: "Monthly Calendar", default_enabled: true, size: WidgetSize::Custom(300, 234), cat: Cat::Calendar, glyph: 0xE787, desc: "The whole month" },
    BuiltinWidgetDef { id: "today", label: "Today", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Calendar, glyph: 0xE8BF, desc: "Date and your next event" },
    BuiltinWidgetDef { id: "week", label: "This Week", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Calendar, glyph: 0xE8C0, desc: "The next seven days" },
    BuiltinWidgetDef { id: "agenda", label: "Upcoming Agenda", default_enabled: false, size: WidgetSize::Custom(316, 214), cat: Cat::Calendar, glyph: 0xE8FD, desc: "Events from your calendars" },
    BuiltinWidgetDef { id: "nextup", label: "Up Next", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Calendar, glyph: 0xE121, desc: "Time until your next event" },
    BuiltinWidgetDef { id: "year", label: "Year Progress", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Calendar, glyph: 0xE9D2, desc: "One dot for every day" },
    BuiltinWidgetDef { id: "system", label: "System Monitor", default_enabled: true, size: WidgetSize::Custom(300, 138), cat: Cat::System, glyph: 0xE9D9, desc: "CPU, memory and GPU" },
    BuiltinWidgetDef { id: "cpu", label: "CPU", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE950, desc: "Processor load with a graph" },
    BuiltinWidgetDef { id: "memory", label: "Memory", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xEEA0, desc: "Memory use with a graph" },
    BuiltinWidgetDef { id: "gpu", label: "GPU", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE7F4, desc: "Graphics load with a graph" },
    BuiltinWidgetDef { id: "network", label: "Network", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xEC05, desc: "Download and upload speed" },
    BuiltinWidgetDef { id: "storage", label: "Storage", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xEDA2, desc: "Free space on your disks" },
    BuiltinWidgetDef { id: "battery", label: "Battery & Power", default_enabled: false, size: WidgetSize::Custom(280, 132), cat: Cat::System, glyph: 0xE83F, desc: "Charge level and power state" },
    BuiltinWidgetDef { id: "batteryring", label: "Battery Ring", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xEBA6, desc: "Charge as a ring" },
    BuiltinWidgetDef { id: "pc", label: "This PC", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE977, desc: "Time since the last restart" },
    BuiltinWidgetDef { id: "devinfo", label: "Developer Info", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xE943, desc: "OS build, load and quick tools" },
    BuiltinWidgetDef { id: "todo", label: "To Do", default_enabled: false, size: WidgetSize::Custom(316, 214), cat: Cat::Work, glyph: 0xE73A, desc: "Tick tasks off on the desktop" },
    BuiltinWidgetDef { id: "search", label: "Quick Search", default_enabled: false, size: WidgetSize::Custom(316, 68), cat: Cat::Work, glyph: 0xE721, desc: "Search apps, files and settings" },
    BuiltinWidgetDef { id: "notes", label: "Quick Notes", default_enabled: false, size: WidgetSize::Custom(300, 186), cat: Cat::Work, glyph: 0xE70B, desc: "The notes from the notch" },
    BuiltinWidgetDef { id: "sticky", label: "Sticky Note", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Work, glyph: 0xE70F, desc: "One yellow note" },
    BuiltinWidgetDef { id: "shortcuts", label: "Quick Launch", default_enabled: false, size: WidgetSize::Custom(300, 152), cat: Cat::Work, glyph: 0xE71D, desc: "Buttons for AetherRS tools" },
    BuiltinWidgetDef { id: "folders", label: "Folders", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xE8B7, desc: "Jump to your folders" },
    BuiltinWidgetDef { id: "recent", label: "Recent Files", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xE81C, desc: "The last files you opened" },
    BuiltinWidgetDef { id: "bin", label: "Recycle Bin", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Work, glyph: 0xE74D, desc: "How full the bin is" },
    BuiltinWidgetDef { id: "notifs", label: "Notifications", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xEA8F, desc: "The three latest" },
    BuiltinWidgetDef { id: "media", label: "Now Playing", default_enabled: false, size: WidgetSize::Custom(316, 154), cat: Cat::Media, glyph: 0xE8D6, desc: "Song, lyrics and controls" },
    BuiltinWidgetDef { id: "mini", label: "Mini Player", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Media, glyph: 0xE768, desc: "Cover art with one button" },
    BuiltinWidgetDef { id: "photo", label: "Photos", default_enabled: false, size: WidgetSize::Custom(316, 316), cat: Cat::Media, glyph: 0xE8B9, desc: "Pictures from your folder" },
    BuiltinWidgetDef { id: "sound", label: "Sound", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Media, glyph: 0xE767, desc: "Volume and mute" },
    BuiltinWidgetDef { id: "toggles", label: "Quick Controls", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Media, glyph: 0xE713, desc: "Wi-Fi, Bluetooth, night light, dark mode" },
    BuiltinWidgetDef { id: "weather", label: "Weather", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE753, desc: "Now and the next five days" },
    BuiltinWidgetDef { id: "news", label: "News", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE900, desc: "Headlines from a source you choose" },
    BuiltinWidgetDef { id: "stocks", label: "Markets", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE9D2, desc: "Stocks, indexes, currencies or crypto" },
    BuiltinWidgetDef { id: "sports", label: "Sports", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE805, desc: "Scores and upcoming games" },
    BuiltinWidgetDef { id: "moon", label: "Moon Phase", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::World, glyph: 0xE708, desc: "Tonight's moon" },
    BuiltinWidgetDef { id: "quote", label: "Daily Thought", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE8BD, desc: "A short line every day" },
];

pub const BUILTIN_IDS: &[&str] = &["clock", "flipclock", "analog", "worldclock", "timer", "calendar", "today", "week", "agenda", "nextup", "year", "system", "cpu", "memory", "gpu", "network", "storage", "battery", "batteryring", "pc", "devinfo", "todo", "search", "notes", "sticky", "shortcuts", "folders", "recent", "bin", "notifs", "media", "mini", "photo", "sound", "toggles", "weather", "news", "stocks", "sports", "moon", "quote"];

/// Command ID base for the shared "Desktop widgets" context submenu (used by `desk_icons.rs` and `wg_menu`).
pub const WG_DESK_CMD_BASE: i32 = 4200;
pub const WG_DESK_CMD_LAST: i32 = 4299;

const CMD_DESK_TOGGLE_MASTER: i32 = WG_DESK_CMD_BASE;
const CMD_DESK_SNAP: i32 = WG_DESK_CMD_BASE + 1;
const CMD_DESK_LOCK: i32 = WG_DESK_CMD_BASE + 2;
const CMD_DESK_AUTOARRANGE: i32 = WG_DESK_CMD_BASE + 3;
const CMD_DESK_OPEN_INI: i32 = WG_DESK_CMD_BASE + 4;
const CMD_DESK_RESET_ALL: i32 = WG_DESK_CMD_BASE + 5;
const CMD_DESK_PRESET_MIN: i32 = WG_DESK_CMD_BASE + 6;
const CMD_DESK_PRESET_PROD: i32 = WG_DESK_CMD_BASE + 7;
const CMD_DESK_PRESET_POWER: i32 = WG_DESK_CMD_BASE + 8;
const CMD_DESK_ADD: i32 = WG_DESK_CMD_BASE + 9;
/// Arrange the taskbar.
pub const CMD_DESK_BAR: i32 = WG_DESK_CMD_BASE + 10;
const CMD_DESK_WIDGET_FIRST: i32 = WG_DESK_CMD_BASE + 20; // index into `all_widget_entries`

/// Preset accent swatch palette for quick right-click customization.
const ACCENT_PRESETS: &[(&str, Option<u32>)] = &[
    ("Auto (Wallpaper)", None),
    ("Aether Blue", Some(0x3B82F6)),
    ("Emerald", Some(0x10B981)),
    ("Violet", Some(0x8B5CF6)),
    ("Amber", Some(0xF59E0B)),
    ("Rose", Some(0xF43F5E)),
    ("Cyan", Some(0x06B6D4)),
];

// ---- System monitor sampling state ----
pub static RAM: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static GPU: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static CPU_IDLE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static CPU_TOTAL: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static PDH_Q: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
pub static PDH_GPU: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
static PDH_TEMP: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
/// How warm the PC is, in degrees Celsius; below 0 = not known.
pub static TEMP: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
/// Some PCs report one number that never changes; it is only shown once it has moved.
static TEMP_FIRST: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static PDH_FAILED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static S_GPU_TICK: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));

// ---- Calendar widget interaction state ----
pub static CAL_OFF: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static CAL_PREV: SyncCell<Cell<D2D_RECT_F>> = SyncCell::new(Cell::new(D2D_RECT_F {
    left: 0.0,
    top: 0.0,
    right: 0.0,
    bottom: 0.0,
}));
pub static CAL_NEXT: SyncCell<Cell<D2D_RECT_F>> = SyncCell::new(Cell::new(D2D_RECT_F {
    left: 0.0,
    top: 0.0,
    right: 0.0,
    bottom: 0.0,
}));
pub static CAL_HEAD: SyncCell<Cell<D2D_RECT_F>> = SyncCell::new(Cell::new(D2D_RECT_F {
    left: 0.0,
    top: 0.0,
    right: 0.0,
    bottom: 0.0,
}));

// ---- Drag / resize state ----
pub static WG_DOWN: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
pub static WG_START_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
}));
pub static WG_START_SCALE: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));

// ---- Board, dynamic slot bindings, declarative hit targets, and external SDK widgets ----
#[derive(Clone)]
struct ActionHit {
    rect: D2D_RECT_F,
    action_id: String,
}

static BOARD: SyncCell<RefCell<WidgetBoard>> = SyncCell::new(RefCell::new(WidgetBoard {
    config: BoardConfig { snap_to_grid: true, grid_size: 16, locked: false },
    items: Vec::new(),
}));
/// Maps each widget slot `0..MAX_WIDGET_SLOTS` to an active widget ID (if assigned).
static SLOT_IDS: SyncCell<RefCell<Vec<Option<String>>>> = SyncCell::new(RefCell::new(Vec::new()));
/// External widgets pushed over `\\.\pipe\aether-widgets`.
static EXTERNAL_SPECS: SyncCell<RefCell<Vec<WidgetSpec>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Clickable action hit rectangles computed during the last `widget_draw` for each slot.
static SLOT_HITS: SyncCell<RefCell<Vec<Vec<ActionHit>>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Optional background click action for each slot.
static SLOT_BG_ACT: SyncCell<RefCell<Vec<Option<String>>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Cached Quick Notes content (invalidated when file mtime/size changes).
static NOTES_CACHE: SyncCell<RefCell<(u64, u64, Vec<String>)>> = SyncCell::new(RefCell::new((0, 0, Vec::new())));

// ---- IPC thread queue ----
static IPC_STARTED: AtomicBool = AtomicBool::new(false);
/// What arrived, each with the program that sent it.
static IPC_QUEUE: OnceLock<Mutex<Vec<(String, WidgetEnvelope)>>> = OnceLock::new();
/// Widget -> the program that sent it.
static OWNERS: SyncCell<RefCell<Vec<(String, String)>>> = SyncCell::new(RefCell::new(Vec::new()));

fn ipc_queue() -> &'static Mutex<Vec<(String, WidgetEnvelope)>> {
    IPC_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

const PREVIEW_SLOT: usize = MAX_WIDGET_SLOTS;

fn ensure_slot_vecs() {
    let mut ids = SLOT_IDS.borrow_mut();
    if ids.len() < MAX_WIDGET_SLOTS {
        ids.resize(MAX_WIDGET_SLOTS, None);
    }
    let mut hits = SLOT_HITS.borrow_mut();
    // One more than the slots: the gallery draws its previews into `PREVIEW_SLOT`.
    if hits.len() <= PREVIEW_SLOT {
        hits.resize_with(PREVIEW_SLOT + 1, Vec::new);
    }
    let mut bg = SLOT_BG_ACT.borrow_mut();
    if bg.len() <= PREVIEW_SLOT {
        bg.resize(PREVIEW_SLOT + 1, None);
    }
}

/// Convert a pill index `pi` into widget slot index `0..MAX_WIDGET_SLOTS`, or `-1` if not a widget pill.
pub fn wg_slot_idx(pi: i32) -> i32 {
    if pi == P_SYS {
        0
    } else if pi == P_CAL {
        1
    } else if pi >= P_WG_EXT && pi < MAXPILLS {
        2 + (pi - P_WG_EXT)
    } else {
        -1
    }
}

/// Convert widget slot index `0..MAX_WIDGET_SLOTS` back into pill index `pi`.
pub fn wg_slot_to_pill(slot: usize) -> i32 {
    match slot {
        0 => P_SYS,
        1 => P_CAL,
        k => P_WG_EXT + (k as i32 - 2),
    }
}

/// Return the widget ID bound to pill `pi`, if any.
pub fn wg_id_for_pill(pi: i32) -> Option<String> {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return None;
    }
    ensure_slot_vecs();
    SLOT_IDS.borrow().get(k as usize).cloned().flatten()
}

/// Return the per-widget visual customization style for pill `pi`.
pub fn wg_style(pi: i32) -> WidgetStyle {
    let Some(id) = wg_id_for_pill(pi) else {
        return WidgetStyle::default();
    };
    BOARD
        .borrow()
        .get(&id)
        .map(|p| p.style)
        .unwrap_or_default()
}

/// Active desktop widget edit-mode session (always starts `false` so widgets are locked against accidental drag/resize).
static WG_EDIT_MODE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Floating Widget Gallery / Picker drawer HWND opened from "+ Add widget" in Edit Mode.
static WG_GALLERY_HWND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// True while the Widget Gallery drawer is open.
static WG_GALLERY_OPEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Hover hit ID inside the Widget Gallery (-1 none, 0..N widget cards, 100..104 preset/footer buttons).
static WG_GALLERY_HOVER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// True while the user explicitly entered Desktop Widget Edit Mode.
pub fn wg_is_edit_mode() -> bool {
    WG_EDIT_MODE.get()
}

/// True whenever desktop widgets are locked against accidental drag/resize (default outside Edit Mode).
pub fn wg_is_locked() -> bool {
    !WG_EDIT_MODE.get()
}

// ============================================================================
// System sampling (CPU / RAM / GPU)
// ============================================================================

fn ft_u(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | (f.dwLowDateTime as u64)
}

pub(crate) fn sys_sample() {
    let mut fi = FILETIME::default();
    let mut fk = FILETIME::default();
    let mut fu = FILETIME::default();
    let got = unsafe {
        GetSystemTimes(
            Some(&mut fi as *mut FILETIME),
            Some(&mut fk as *mut FILETIME),
            Some(&mut fu as *mut FILETIME),
        )
    };
    if got.is_ok() {
        let idle = ft_u(fi);
        let total = ft_u(fk).wrapping_add(ft_u(fu));
        let prev_total = CPU_TOTAL.get();
        if prev_total != 0 && total > prev_total {
            let di = idle.wrapping_sub(CPU_IDLE.get()) as f64;
            let dt = total.wrapping_sub(prev_total) as f64;
            let v = 100.0 * (1.0 - di / dt);
            CPU.set(v.clamp(0.0, 100.0) as f32);
        }
        CPU_IDLE.set(idle);
        CPU_TOTAL.set(total);
    }

    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
        RAM.set(ms.dwMemoryLoad as f32);
    }

    if PDH_FAILED.get() {
        return;
    }
    if PDH_Q.get().is_null() {
        let mut q = PDH_HQUERY(std::ptr::null_mut());
        let mut c = PDH_HCOUNTER(std::ptr::null_mut());
        let path = to_wide_z(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        let open_ok = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } == 0;
        let add_ok = open_ok && unsafe { PdhAddEnglishCounterW(q, pcw(&path), 0, &mut c) } == 0;
        if !add_ok {
            PDH_FAILED.set(true);
            if !q.0.is_null() {
                let _ = unsafe { PdhCloseQuery(q) };
            }
            return;
        }
        PDH_Q.set(q.0);
        PDH_GPU.set(c.0);
        // Not every PC tells how warm it is; then there is simply no number.
        let mut t = PDH_HCOUNTER(std::ptr::null_mut());
        let zones = to_wide_z(r"\Thermal Zone Information(*)\Temperature");
        // SAFETY: the query is open; the text ends with a zero.
        PDH_TEMP.set(if unsafe { PdhAddEnglishCounterW(q, pcw(&zones), 0, &mut t) } == 0 { t.0 } else { std::ptr::null_mut() });
        let _ = unsafe { PdhCollectQueryData(q) };
        return;
    }

    let tick = S_GPU_TICK.get();
    S_GPU_TICK.set(tick.wrapping_add(1));
    if (tick & 1) != 0 {
        return;
    }
    let q = PDH_HQUERY(PDH_Q.get());
    let c = PDH_HCOUNTER(PDH_GPU.get());
    let _ = unsafe { PdhCollectQueryData(q) };
    if !PDH_TEMP.get().is_null() {
        // In Kelvin; the warmest place counts.
        let warm = pdh_values(PDH_HCOUNTER(PDH_TEMP.get())).into_iter().fold(0.0, f64::max) - 273.15;
        if (5.0..=125.0).contains(&warm) {
            let warm = warm as f32;
            if TEMP_FIRST.get() < 0.0 {
                TEMP_FIRST.set(warm);
            }
            if TEMP.get() >= 0.0 || (warm - TEMP_FIRST.get()).abs() > 0.5 {
                TEMP.set(warm);
            }
        }
    }
    if let Some(sum) = Some(pdh_values(c)).filter(|v| !v.is_empty()).map(|v| v.iter().sum::<f64>()) {
        GPU.set(sum.min(100.0) as f32);
    }
}

/// Every value of a counter with several places, those that are valid.
fn pdh_values(c: PDH_HCOUNTER) -> Vec<f64> {
    let mut buf_size: u32 = 0;
    let mut item_count: u32 = 0;
    let st = unsafe {
        PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, None)
    };
    if st != PDH_MORE_DATA || buf_size == 0 {
        return Vec::new();
    }
    let mut buf: Vec<u64> = vec![0u64; (buf_size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let st = unsafe {
        PdhGetFormattedCounterArrayW(
            c,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            Some(items),
        )
    };
    if st != 0 {
        return Vec::new();
    }
    // SAFETY: Windows filled that many entries at the beginning of the buffer.
    let list = unsafe { std::slice::from_raw_parts(items, item_count as usize) };
    // SAFETY: the format asked for was a floating-point number.
    list.iter().filter(|i| i.FmtValue.CStatus == 0).map(|i| unsafe { i.FmtValue.Anonymous.doubleValue }).collect()
}

pub(crate) fn sys_release() {
    let q = PDH_Q.get();
    if !q.is_null() {
        let _ = unsafe { PdhCloseQuery(PDH_HQUERY(q)) };
    }
    PDH_Q.set(std::ptr::null_mut());
    PDH_TEMP.set(std::ptr::null_mut());
    CPU_TOTAL.set(0);
}

fn widget_covered(p: &Pill) -> bool {
    if !DESK_LAYER.get() || !FG_VALID.get() {
        return false;
    }
    let fg = FG_RECT.get();
    fg.left <= p.x && fg.top <= p.y && fg.right >= p.x + p.w && fg.bottom >= p.y + p.ht
}

/// True when at least one visible Flip Clock widget explicitly enabled live seconds.
pub(crate) fn flip_seconds_active() -> bool {
    if !wg_visible("flipclock") {
        return false;
    }
    let board = BOARD.borrow();
    board.items.iter().any(|p| p.enabled && wg_kind(&p.id) == "flipclock" && p.style.flip_seconds)
}

/// Register Widgets hooks into `super::hooks` (called by `aethershell.exe` and `aetherwidgets.exe`;
/// never called by `aetherisland.exe` so LTO strips the entire widgets module from Island).
pub fn register_widgets_hooks() {
    use super::hooks;
    hooks::H_WG_ON_SECOND.set(widgets_on_second);
    hooks::H_WG_SECOND_TIMER.set(second_timer);
    hooks::H_WG_STAGE_WATCH.set(stage_watch);
}

/// Tick once a second only while something on screen moves every second.
pub(crate) fn second_timer() {
    static ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
    let want = wg_visible("analog")
        || flip_seconds_active()
        || (super::hooks::focus_view().0 == 1 && (wg_visible("timer") || bar_live(Part::Timer)));
    if want != ON.replace(want) {
        if want {
            set_timer(T_WGSEC, 1000);
        } else {
            kill_timer(T_WGSEC);
        }
    }
}

/// Enable/pause `T_SYSW` sampling depending on whether the System Monitor widget is visible and uncovered,
/// and lazily launch the external widget Named Pipe listener when desktop widgets are enabled.
pub fn widgets_visibility() {
    pills_ensure();
    if WIDGETS.get() {
        widgets_start_ipc();
    }
    let on = SAMPLED.iter().any(|id| wg_visible(id)) || (super::state::BAR_STAT.get() || bar_live(Part::Speed)) && !FULLSCREEN.get();
    second_timer();
    if on && !SYS_TIMER.get() {
        SYS_TIMER.set(true);
        sys_sample();
        set_timer(T_SYSW, 3000);
    } else if !on && SYS_TIMER.get() {
        SYS_TIMER.set(false);
        kill_timer(T_SYSW);
        sys_release();
    }
}

// ============================================================================
// Calendar math helpers
// ============================================================================

fn cal_month() -> (i32, i32) {
    let st = unsafe { GetLocalTime() };
    let t = st.wYear as i32 * 12 + (st.wMonth as i32 - 1) + CAL_OFF.get();
    (t.div_euclid(12), t.rem_euclid(12) + 1)
}

fn days_in(y: i32, m: i32) -> i32 {
    match m {
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn first_dow(y: i32, m: i32) -> i32 {
    let st = SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        wDay: 1,
        ..Default::default()
    };
    let mut ft = FILETIME::default();
    let mut back = SYSTEMTIME::default();
    if unsafe { SystemTimeToFileTime(&st, &mut ft) }.is_ok() {
        let _ = unsafe { FileTimeToSystemTime(&ft, &mut back) };
    }
    back.wDayOfWeek as i32
}

fn cal_rows() -> i32 {
    let (y, m) = cal_month();
    (first_dow(y, m) + days_in(y, m) + 6) / 7
}

// ============================================================================
// Event-Driven Refresh Hooks (0% Idle CPU)
// ============================================================================

fn invalidate_widget_by_id(target_id: &str) {
    ensure_slot_vecs();
    let ids = SLOT_IDS.borrow();
    let pills = PILLS.borrow();
    for (slot, maybe_id) in ids.iter().enumerate() {
        // All copies of a kind show the same data; a copy by its own name only itself.
        if maybe_id.as_deref().is_some_and(|id| id == target_id || wg_kind(id) == target_id) {
            let pi = wg_slot_to_pill(slot) as usize;
            if let Some(p) = pills.get(pi) {
                if !p.h.0.is_null() && p.shown && !widget_covered(p) {
                    w12_invalidate(p.h, None, false);
                }
            }
        }
    }
}

/// Repaint clock/calendar/agenda widgets only if enabled, shown, and uncovered.
pub fn widgets_on_clock_tick() {
    for id in ["clock", "flipclock", "agenda", "worldclock", "today", "week", "nextup", "year", "moon", "quote", "pc", "devinfo"] {
        invalidate_widget_by_id(id);
    }
    bar_event_tick();
}

/// Repaint battery and notes widgets on slow 10s status ticks when visible and uncovered.
pub fn widgets_on_status_tick() {
    for id in ["battery", "batteryring", "notes", "todo", "sticky", "notifs", "toggles", "timer"] {
        invalidate_widget_by_id(id);
    }
    for f in [Feed::Drives, Feed::Bin, Feed::Recents, Feed::Photo, Feed::Weather] {
        if wg_visible(f.widget()) || matches!(f, Feed::Weather) && super::state::BAR_WEATHER.get() || f == Feed::Bin && bar_live(Part::Bin) {
            feed_want(f);
        }
    }
    second_timer();
}

/// Wi-Fi or Bluetooth was switched, or its state was read.
pub fn widgets_on_radio() {
    invalidate_widget_by_id("toggles");
}

/// Repaint calendar and agenda widgets immediately when iCal feeds finish syncing.
pub fn widgets_on_calsync() {
    for id in ["calendar", "agenda", "today", "week", "nextup"] {
        invalidate_widget_by_id(id);
    }
    bar_event_tick();
}

// ============================================================================
// External SDK Named Pipe Server (`\\.\pipe\aether-widgets`) — 0% Idle CPU
// ============================================================================

/// Start the blocking Named Pipe listener thread once when desktop widgets are enabled.
pub fn widgets_start_ipc() {
    if IPC_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("aether-widget-ipc".into())
        .stack_size(128 * 1024)
        .spawn(widget_pipe_loop);
}

fn widget_pipe_loop() {
    let pipe_w = to_wide_z(PIPE_NAME);
    // Without the list of who may send, Windows' default rights would apply: rather no pipe at all.
    let Some(sec) = crate::shell_ipc::CurrentUserPipeSec::build() else {
        IPC_STARTED.store(false, Ordering::SeqCst);
        return;
    };
    loop {
        if QUITTING.get() {
            break;
        }
        let h = unsafe {
            CreateNamedPipeW(
                pcw(&pipe_w),
                PIPE_ACCESS_INBOUND,
                NAMED_PIPE_MODE(
                    PIPE_TYPE_BYTE.0
                        | PIPE_READMODE_BYTE.0
                        | PIPE_WAIT.0
                        | PIPE_REJECT_REMOTE_CLIENTS.0,
                ),
                PIPE_UNLIMITED_INSTANCES,
                0,
                aether_widget_sdk::MAX_IPC_LINE_BYTES_V2 as u32,
                0,
                Some(sec.as_ptr()),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.0.is_null() {
            std::thread::sleep(std::time::Duration::from_secs(2));
            continue;
        }
        let connected = match unsafe { ConnectNamedPipe(h, None) } {
            Ok(()) => true,
            Err(e) => e.code() == windows::core::HRESULT::from_win32(ERROR_PIPE_CONNECTED.0),
        };
        if connected && !QUITTING.get() {
            let data = crate::shell_ipc::read_client(h, aether_widget_sdk::MAX_IPC_LINE_BYTES_V2, crate::shell_ipc::CLIENT_MS);
            let mut pid = 0u32;
            // SAFETY: the pipe is open; `pid` lives for the call.
            let _ = unsafe { windows::Win32::System::Pipes::GetNamedPipeClientProcessId(h, &mut pid) };
            let who = crate::addons::admit(pid, crate::addons::Place::Desktop);
            let text = if who.is_some() { String::from_utf8_lossy(&data) } else { "".into() };
            let mut pushed = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match WidgetEnvelope::parse_json_line(trimmed) {
                    Ok(env) => {
                        if let Ok(mut q) = ipc_queue().lock() {
                            if q.len() < 64 {
                                q.push((who.as_ref().map(|p| p.path.clone()).unwrap_or_default(), env));
                                pushed = true;
                            }
                        }
                    }
                    Err(_) => {
                        if let Some(ref p) = who {
                            crate::addons::record_failure(&p.path, &p.name, "Malformed widget IPC payload");
                        }
                    }
                }
            }
            if pushed {
                let mh = MSG.get();
                if !mh.0.is_null() {
                    let _ = unsafe { PostMessageW(Some(mh), WM_W12_WIDGET_IPC, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        let _ = unsafe { DisconnectNamedPipe(h) };
        let _ = unsafe { CloseHandle(h) };
    }
}

/// Process queued external SDK widget envelopes on the UI thread (`WM_W12_WIDGET_IPC`).
pub fn widgets_drop_switched_off() {
    let gone: Vec<String> = OWNERS.borrow().iter().filter(|o| !crate::addons::stays(&o.1, crate::addons::Place::Desktop)).map(|o| o.0.clone()).collect();
    if !gone.is_empty() {
        OWNERS.borrow_mut().retain(|o| !gone.contains(&o.0));
        EXTERNAL_SPECS.borrow_mut().retain(|e| !gone.contains(&e.id));
        relayout();
    }
}

/// Process queued external SDK widget envelopes on the UI thread (`WM_W12_WIDGET_IPC`).
pub fn widgets_handle_ipc() {
    feeds_deliver();
    let batch: Vec<(String, WidgetEnvelope)> = match ipc_queue().lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(_) => return,
    };
    if batch.is_empty() {
        return;
    }
    let mut need_relayout = false;
    let mut updated_ids: Vec<String> = Vec::new();
    for (from, env) in batch {
        match env {
            WidgetEnvelope::Upsert(spec) => {
                let id = spec.id.clone();
                {
                    // A program has its own widgets, and only a few of them.
                    let mut owners = OWNERS.borrow_mut();
                    match owners.iter().find(|o| o.0 == id) {
                        Some(o) if o.1 != from => continue,
                        Some(_) => {}
                        None if owners.iter().filter(|o| o.1 == from).count() >= crate::addons::WIDGETS => continue,
                        None => owners.push((id.clone(), from)),
                    }
                }
                {
                    let mut b = BOARD.borrow_mut();
                    let pl = b.ensure(&id, true);
                    pl.enabled = true;
                    if let Some(st) = spec.style {
                        pl.style = st;
                    }
                }
                let mut exts = EXTERNAL_SPECS.borrow_mut();
                if let Some(pos) = exts.iter().position(|e| e.id == id) {
                    let size_changed = exts[pos].size != spec.size;
                    exts[pos] = spec;
                    if size_changed {
                        need_relayout = true;
                    }
                } else {
                    exts.push(spec);
                    need_relayout = true;
                }
                updated_ids.push(id);
            }
            WidgetEnvelope::Remove { id } => {
                if !OWNERS.borrow().iter().any(|o| o.0 == id && o.1 == from) {
                    continue;
                }
                OWNERS.borrow_mut().retain(|o| o.0 != id);
                EXTERNAL_SPECS.borrow_mut().retain(|e| e.id != id);
                need_relayout = true;
            }
            WidgetEnvelope::ClearExternal => {
                // Only what this program sent itself.
                let mine: Vec<String> = OWNERS.borrow().iter().filter(|o| o.1 == from).map(|o| o.0.clone()).collect();
                OWNERS.borrow_mut().retain(|o| o.1 != from);
                EXTERNAL_SPECS.borrow_mut().retain(|e| !mine.contains(&e.id));
                need_relayout = true;
            }
        }
    }
    if need_relayout {
        widgets_save();
        relayout();
    } else {
        for id in updated_ids {
            invalidate_widget_by_id(&id);
        }
    }
}

