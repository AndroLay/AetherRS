// The notch's state and its pipe for messages from other programs.
// Notch island: one layered window with per-pixel alpha; idle, peek, HUD, and open states.
// Pomodoro uses a single one-shot timer; quick notes use notes.txt in the shell folder (UTF-8).
use super::prelude::*;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
// GlobalFree lives in Win32::Foundation (already in the prelude), not System::Memory.
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};

// ---------------------------------------------------------------- constants and globals
// Notch control IDs (the NI_* enum in the source). Used only in this file.
/// Room around the open panel for its shadow (96-DPI units).
const NT_SHADOW: f32 = 18.0;
/// Width of the open notch, and from which width on the greeting has a place of its own.
const NT_OPEN_W: f32 = 880.0;
const NT_GREETS: f32 = 780.0;
const NI_PREV: i32 = 1;
const NI_PLAY: i32 = 2;
const NI_NEXT: i32 = 3;
const NI_MEDIA: i32 = 4;
const NI_TAB: i32 = 10;
const NI_RING: i32 = 20;
const NI_FSKIP: i32 = 22;
const NI_PMTOG: i32 = 23;
const NI_PMGO: i32 = 30;
const NI_PMSTOP: i32 = 31;
const NI_FDOWN: i32 = 400; // 400..403: focus tab, less in this row (work, rest, long rest, rounds)
const NI_FUP: i32 = 410; // 410..413: more
const NI_FVAL: i32 = 420; // 420..422: type the length
const NI_NOTE: i32 = 40;
const NI_NOTEFILE: i32 = 41;
const NI_SEEK: i32 = 42; // click on the media progress bar: seek to position
const NI_NOTEROW: i32 = 50; // 50..54
const NI_SYS: i32 = 60;
const NI_NET: i32 = 61;
const NI_BAT: i32 = 62;
const NI_MUTE: i32 = 63;
const NI_VOLTRK: i32 = 64;
const NI_SYS_MEDIA: i32 = 65; // "Media" chip on the System card: enable/disable the media island
const NI_SYS_ALWAYS: i32 = 66; // "Auto-hide"/"Always show" chip on the System card: notchalways
const NI_SYS_LYR: i32 = 67; // "Lyrics" chip in the notch Settings panel: notchlyrics
const NI_SYS_MEDTEMP: i32 = 68; // "Keep"/"Temporary" chip in the notch Settings panel: notchmedtemp
const NI_SET: i32 = 94; // gear button: open/close the notch Settings panel
const NI_SET_NOTIF: i32 = 95; // Settings panel: open Windows Notification settings
const NI_BODY: i32 = 70;
const NI_NOTIF: i32 = 71; // notification card in the HUD: open its app
const NI_NOTIF_ROW: i32 = 80; // 80..91: notification rows (single click expands wider, double click opens)
const NI_NOTIF_DISMISS: i32 = 300; // 300..311: per-row dismiss / Delete buttons
const NI_NOTIF_HUD_X: i32 = 315; // dismiss button on live HUD notification card
const NI_NOTIF_SRC: i32 = 320; // 320..331: clickable App · Source badges
const NI_NOTIF_OPEN: i32 = 340; // 340..351: expanded card Open buttons
const NI_NOTIF_COPY: i32 = 360; // 360..371: expanded card Copy buttons
const NT_NOTIF_VIS_MAX: usize = 12;
const NI_ACT_OPEN: i32 = 130; // external Aether Island IPC v2 activity card: open validated deep_link
const NI_ACT_DISMISS: i32 = 131; // dismiss active external Aether Island activity
const NI_ACT_BTN: i32 = 132; // 132..134: up to 3 IPC v2 action callback buttons
// Notch Drop Shelf (multi-file / app hold tray for drag-out, Copy, and Move)
const NTT_SHELF: i32 = 5;
const NTT_CUSTOM: i32 = 7;
// Inline Notch Edit Mode controls (600..690, collision-free)
const NI_EDIT: i32 = 600;
const NI_EDIT_DONE: i32 = 601;
const NI_EDIT_RESET: i32 = 602;
const NI_EDIT_SZ_DN: i32 = 603;
const NI_EDIT_SZ_UP: i32 = 604;
const NI_EDIT_W_DN: i32 = 605;
const NI_EDIT_W_UP: i32 = 606;
const NI_EDIT_H_DN: i32 = 607;
const NI_EDIT_H_UP: i32 = 608;
const NI_EDIT_GAP_DN: i32 = 609;
const NI_EDIT_GAP_UP: i32 = 610;
const NI_EDIT_ALIGN: i32 = 612; // 612..614: Left, Center, Right
const NI_EDIT_MAIN: i32 = 616;  // set active page as Main Page
const NI_EDIT_RENAME: i32 = 617; // start/commit inline rename of active page
const NI_EDIT_CUSTOM_ADD: i32 = 618; // add/toggle custom page
const NI_EDIT_PAGE: i32 = 620;  // 620..627: enable/disable page by PAGES index
const NI_EDIT_CARD: i32 = 640;  // 640..643: toggle/restore card by CARDS index
const NI_EDIT_HIDE_CARD: i32 = 650; // 650..653: hide a card directly on the Notch
// Floating Notch Edit Studio controls (Part C: 4-tab visual studio directly below live Notch)
const NI_EDIT_TAB: i32 = 660;       // 660..663: Layout & Cards | Appearance | Type & Motion | Sound & Alerts
const NI_EDIT_ALL_SET: i32 = 665;   // Open full Settings > Personalisation > Notch
const NI_EDIT_SHAPE: i32 = 670;     // 670..672: Floating | Attached | Flat Top
const NI_EDIT_PAD_DN: i32 = 674;
const NI_EDIT_PAD_UP: i32 = 675;
const NI_EDIT_RAD_DN: i32 = 676;
const NI_EDIT_RAD_UP: i32 = 677;
const NI_EDIT_BORDER: i32 = 680;    // 680..682: Off | Subtle | Accent
const NI_EDIT_SHADOW: i32 = 684;    // 684..686: 0% | 50% | 100%
const NI_EDIT_ANIM: i32 = 688;      // 688..691: Spring | Smooth | Fast | Off
const NI_EDIT_SOUND_TEST: i32 = 694;
const NI_EDIT_SOUND_OPEN: i32 = 695;
const NI_EDIT_NOTIF_OPEN: i32 = 696;
const NI_EDIT_RAD_SL: i32 = 710;    // 710..715: 8, 12, 16, 22, 28, 32 px
const NI_EDIT_PAD_SL: i32 = 716;    // 716..720: 8, 12, 14, 18, 22 px
const NI_EDIT_GAP_SL: i32 = 722;    // 722..726: 6, 9, 12, 16, 20 px
const NI_EDIT_SHAD_SL: i32 = 728;   // 728..732: 0, 25, 50, 75, 100 %
const NI_EDIT_ACC_SL: i32 = 734;    // 734=Auto, 735..740=accent swatches
const NT_EDIT_GAP: f32 = 12.0;
const NT_EDIT_STUDIO_H: f32 = 312.0;
const NI_SHELF_DRAG_ALL: i32 = 140;
const NI_SHELF_COPY_ALL: i32 = 141;
const NI_SHELF_CUT_ALL: i32 = 142;
const NI_SHELF_CLEAR: i32 = 143;
const NI_SHELF_ITEM: i32 = 150; // 150..213 (up to 64 items)
const NI_SHELF_DEL: i32 = 220; // 220..283 (remove single item)
const NT_SHELF_MAX: usize = 64;

#[derive(Clone, Copy, Default)]
struct NtGeo {
    w: f32,
    h: f32,
    rad: f32,
    e: f32,
    a: f32,
}
const NT_GEO_ZERO: NtGeo = NtGeo { w: 0.0, h: 0.0, rad: 0.0, e: 0.0, a: 0.0 };

// Notch state used by other files (hotkeys.rs). g_ntState and g_ntHud (state.rs:466).
pub static NT_STATE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NT_IDLE));
pub static NT_HUD_KIND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(HUD_VOL));

static NT_EDGE: SyncCell<Cell<EdgeHold>> = SyncCell::new(Cell::new(EdgeHold { since: None, blocked: false }));
static NT_DROP_HOLD: SyncCell<Cell<DropHold>> = SyncCell::new(Cell::new(DropHold { dragging: false, since: None }));
static NT_POLL_MS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static NT_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static NT_PREV_FG: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static NT_SHOWN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_HOVER_PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// temporary peek (new song / play-pause change) uses the full view, not compact
static NT_FULL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// previous media status (4 = playing, 5 = paused) to detect play/pause changes
static NT_PLAY_PREV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_TRACK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_NO_HIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_BRI_INIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_PREV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NT_IDLE));
static NT_TAB: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NTT_HOME));
// Notch Settings panel (gear button in the tab row); replaces the tab content while open.
static NT_SET: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// Direct Notch Edit Mode: floating 4-tab Notch Edit Studio card below live Notch + smooth drag-and-drop.
static NT_EDIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_EDIT_TAB: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
static NT_DRAG_LAST_MS: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
// Drag-and-drop state in Edit Mode: kind (0=none, 1=tab, 2=card), item index in PAGES/CARDS, start x, cur x, active.
static NT_DRAG_KIND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_DRAG_ITEM: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static NT_DRAG_X0: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_DRAG_CX: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_DRAG_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// Rendered tab positions (PAGES index, (left, right)) in logical notch coords for drag-and-drop.
static NT_TAB_RECTS: SyncCell<RefCell<Vec<(usize, (f32, f32))>>> = SyncCell::new(RefCell::new(Vec::new()));
// Inline page rename state: PAGES index being renamed (-1 = none) + typed text.
static NT_RENAME_IDX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_RENAME_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static NT_FROM: SyncCell<Cell<NtGeo>> = SyncCell::new(Cell::new(NT_GEO_ZERO));
static NT_TO: SyncCell<Cell<NtGeo>> = SyncCell::new(Cell::new(NT_GEO_ZERO));
static NT_T0: SyncCell<Cell<i64>> = SyncCell::new(Cell::new(0));
static NT_T: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));
static NT_BRI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
// Notch button records (like PAN_HIT in panel.rs). NT_HIT_EMPTY mirrors the private PAN_HIT_EMPTY in panel.rs.
const NT_HIT_EMPTY: PanHitRec = PanHitRec { r: D2D_RECT_F { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 }, id: 0 };
static NT_HIT: SyncCell<RefCell<[PanHitRec; NT_MAXHIT as usize]>> =
    SyncCell::new(RefCell::new([NT_HIT_EMPTY; NT_MAXHIT as usize]));
static NT_N_HIT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_HOV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_DOWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_OX: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_OY: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_NOTE: SyncCell<RefCell<[u16; 301]>> = SyncCell::new(RefCell::new([0; 301]));
static NT_NOTE_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_COPIED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_SAVED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static NT_COPIED_T: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static NT_START: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static NT_LAST_TITLE: SyncCell<RefCell<[u16; 200]>> = SyncCell::new(RefCell::new([0; 200]));
// Brightness notification registration (RegisterPowerSettingNotification); 0 when not registered.
static NT_BRI_REG: SyncCell<Cell<HPOWERNOTIFY>> = SyncCell::new(Cell::new(HPOWERNOTIFY(0)));
static NT_SEC: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
static NT_NOTES: SyncCell<RefCell<[[u16; 160]; 5]>> = SyncCell::new(RefCell::new([[0; 160]; 5]));
static NT_NOTE_T: SyncCell<RefCell<[[u16; 20]; 5]>> = SyncCell::new(RefCell::new([[0; 20]; 5]));
static NT_N_NOTES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_ROUND: SyncCell<RefCell<Option<ID2D1StrokeStyle>>> = SyncCell::new(RefCell::new(None));
static NT_GROW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_LAYER_AUTO: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
static NT_VOL_L: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_VOL_R: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_WHEEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
// Last Caps Lock state (0 off, 1 on, -1 not read yet): message only on change.
static NT_CAPS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
// Pomodoro: 0 none, 1 running, 2 paused.
/// Focus session shown instead of the real one, for pictures.
static PM_SHOWN: SyncCell<RefCell<Option<crate::focus::Focus>>> = SyncCell::new(RefCell::new(None));
/// The row of the focus tab that is typed into (-1 = none), and what was typed.
static NT_F_EDIT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_F_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
// Media paused: the island stays visible for at most NT_PAUSE_MS since the pause started (GetTickCount64).
static NT_PAUSE_T0: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
const NT_PAUSE_MS: u64 = 5 * 60 * 1000;
// X of the last click (window coordinates) for seeking on the progress bar (NI_SEEK).
static NT_CLICK_X: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
// Last drawn progress bar line: left, right, and center y (window pixels).
static NT_TL_BAR: SyncCell<Cell<(f32, f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0, 0.0)));
// Live drag-scrub state on the media timeline (-1.0 when idle, 0.0..=1.0 while dragging).
static NT_SCRUB_FRAC: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
static NT_SCRUB_LAST_MS: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
// Custom timer duration (minutes), limited to 5..180 and adjustable with the +/- buttons.

#[derive(Clone)]
struct ShelfItem {
    path: String,
    name: String,
    meta: String,
    is_dir: bool,
    is_app: bool,
}

static NT_SHELF: SyncCell<RefCell<Vec<ShelfItem>>> = SyncCell::new(RefCell::new(Vec::new()));
static NT_DROP_HOVER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_DROP_PEEK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_SHELF_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_SHELF_STATUS: SyncCell<RefCell<(String, u64)>> = SyncCell::new(RefCell::new((String::new(), 0)));
static NT_SHELF_PRESS: SyncCell<Cell<(i32, i32, i32)>> = SyncCell::new(Cell::new((-1, 0, 0)));
static NT_DROP_TARGET: SyncCell<RefCell<Option<windows::Win32::System::Ole::IDropTarget>>> =
    SyncCell::new(RefCell::new(None));

fn nt_tick64() -> u64 {
    // SAFETY: GetTickCount64 has no arguments and no preconditions.
    unsafe { GetTickCount64() }
}

fn nt_local_time() -> SYSTEMTIME {
    // SAFETY: GetLocalTime has no arguments and no preconditions.
    unsafe { GetLocalTime() }
}

// ---------------------------------------------------------------- focus session (crate::focus)
/// The line of the focus session among the live infos.
pub const FOCUS_ID: &str = "aether.focus";

fn pm() -> crate::focus::Focus {
    PM_SHOWN.borrow().clone().unwrap_or_else(crate::focus::current)
}

/// 0 = idle, 1 = running, 2 = paused
fn pm_state(f: &crate::focus::Focus) -> i32 {
    match f.run {
        crate::focus::Run::Idle => 0,
        crate::focus::Run::Until(_) => 1,
        crate::focus::Run::Paused(_) => 2,
    }
}

fn pm_left_of(f: &crate::focus::Focus) -> i32 {
    f.left_ms(crate::focus::now_ms()).div_ceil(1000) as i32
}

fn pm_running() -> bool {
    pm().running()
}

/// Shows the session as a live info and waits for the next moment at which it looks different: the next minute, in the
/// last minute the next second, and the end. Nothing ticks while the session is idle or paused.
fn pm_sync() {
    let wnd = NT_WND.get();
    if wnd.0.is_null() {
        return;
    }
    let f = pm();
    let left = f.left_ms(crate::focus::now_ms());
    if pm_state(&f) == 0 {
        super::island_host::retract(FOCUS_ID);
    } else {
        use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
        let says = if left > 60_000 { format!("{} min", left.div_ceil(60_000)) } else { format!("{} s", left.div_ceil(1000)) };
        let part = 1.0 - (left as f32 / f.total_ms().max(1) as f32).clamp(0.0, 1.0);
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        let round = tr(&format!("Round {} of {}", f.round, f.rounds));
        let a = Activity::new(FOCUS_ID, "Clock", tr(f.phase.label()))
            .category(ActivityCategory::Timer)
            .priority(ActivityPriority::High)
            .state(if f.running() { ActivityState::Running } else { ActivityState::Paused })
            .subtitle(if f.running() { format!("{says} \u{00B7} {round}") } else { format!("{} \u{00B7} {says}", tr("Paused")) })
            .badge(says)
            .progress(part)
            .deep_link("app:clock")
            .action("toggle", if f.running() { "Pause" } else { "Resume" })
            .action("skip", "Skip")
            .action("stop", "Stop");
        super::island_host::publish(Some(a), None);
    }
    // SAFETY: a timer of the notch window, which exists (checked above).
    unsafe {
        if f.running() {
            let step = if left > 60_000 { 60_000 } else { 1000 };
            let wait = left.saturating_sub(1) % step + 20;
            SetTimer(Some(wnd), 4, wait as u32, None);
        } else {
            let _ = KillTimer(Some(wnd), 4);
        }
    }
}

fn pm_change(f: impl FnOnce(&mut crate::focus::Focus)) {
    crate::focus::change(f);
    pm_sync();
}

fn pm_toggle() {
    pm_change(|f| f.toggle(crate::focus::now_ms()));
}

/// A button of the live info.
pub fn focus_act(what: &str) {
    match what {
        "toggle" => pm_toggle(),
        "skip" => pm_change(|f| f.skip(crate::focus::now_ms())),
        "stop" => pm_change(|f| f.stop()),
        _ => return,
    }
    notch_invalidate();
}

/// The session was changed by Clock or another part of the desktop.
fn pm_news() {
    crate::focus::forget();
    pm_sync();
    super::widgets::widgets_on_second();
    super::widgets::second_timer();
    notch_invalidate();
}

/// End the part that is over, ring, and say what comes now. Also called by the widget, for a desktop without a notch.
pub fn focus_end_if_due() {
    if crate::focus::current().due(crate::focus::now_ms()) {
        if let Some(f) = crate::focus::finish_if_due() {
            crate::tones::once();
            nt_pm_done(&f);
        }
    }
}

/// The session for the desktop widget: state (0 = idle, 1 = running, 2 = paused), seconds left, length of this part.
pub fn focus_view() -> (i32, i32, i32) {
    let f = pm();
    (pm_state(&f), pm_left_of(&f), (f.total_ms() / 1000).max(1) as i32)
}

pub fn focus_phase() -> crate::focus::Phase {
    pm().phase
}

pub fn focus_toggle() {
    pm_toggle();
    notch_invalidate();
}

/// Stop, or pick the next length while idle.
pub fn focus_reset() {
    pm_change(|f| {
        if f.run == crate::focus::Run::Idle {
            const LENGTHS: [u32; 5] = [15, 25, 45, 60, 90];
            let now = f.work / 60;
            f.work = LENGTHS.iter().copied().find(|&m| m > now).unwrap_or(LENGTHS[0]) * 60;
        } else {
            f.stop();
        }
    });
    notch_invalidate();
}

/// The rows of the focus tab: less, more, or a typed length. Row 3 = rounds.
fn focus_step(row: i32, by: i32) {
    use crate::focus::Phase;
    pm_change(|f| {
        let (p, unit) = match row {
            0 => (Phase::Work, 300),
            1 => (Phase::Rest, 60),
            2 => (Phase::Long, 300),
            _ => {
                f.rounds = f.rounds.saturating_add_signed(by).clamp(1, 12);
                f.round = f.round.min(f.rounds);
                return;
            }
        };
        // From a typed 23 minutes on to 25, not to 28.
        let now = f.length(p);
        let to = if by > 0 { (now / unit + 1) * unit } else { now.saturating_sub(1) / unit * unit };
        f.set_length(p, to.max(60));
    });
}

/// Take over what was typed, when it is a length.
fn focus_typed_done() {
    use crate::focus::Phase;
    let row = NT_F_EDIT.replace(-1);
    let text = std::mem::take(&mut *NT_F_BUF.borrow_mut());
    if let (0..=2, Some(secs)) = (row, crate::focus::read_length(&text)) {
        pm_change(|f| f.set_length([Phase::Work, Phase::Rest, Phase::Long][row as usize], secs));
    }
}

/// A character for the length being typed. True = it was for us.
fn focus_char(c: u16) -> bool {
    if NT_F_EDIT.get() < 0 {
        return false;
    }
    let mut b = NT_F_BUF.borrow_mut();
    match char::from_u32(u32::from(c)) {
        Some('\u{8}') => drop(b.pop()),
        Some(k) if (k.is_ascii_digit() || k == ':') && b.len() < 8 => b.push(k),
        _ => {}
    }
    true
}

// ---------------------------------------------------------------- quick notes (notes.txt in the shell folder, UTF-8)
fn nt_note_path() -> PathBuf {
    PathBuf::from(DIR.borrow().as_str()).join("notes.txt")
}

// Last 5 lines, newest first; only the file tail (max. 16 KB) is read.
fn nt_notes_load() {
    NT_N_NOTES.set(0);
    let Ok(mut f) = std::fs::File::open(nt_note_path()) else {
        return;
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let want = size.min(16384);
    let truncated = size > want;
    if truncated && f.seek(SeekFrom::Start(size - want)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if (&mut f).take(want).read_to_end(&mut buf).is_err() {
        return;
    }
    let st = nt_local_time();
    let today: Vec<u16> = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
        .encode_utf16()
        .collect();
    let mut end = buf.len();
    while end > 0 && NT_N_NOTES.get() < 5 {
        let mut e = end;
        while e > 0 && (buf[e - 1] == b'\n' || buf[e - 1] == b'\r') {
            e -= 1;
        }
        let mut s = e;
        while s > 0 && buf[s - 1] != b'\n' {
            s -= 1;
        }
        let mut a = s;
        if a + 3 <= e && buf[a] == 0xEF && buf[a + 1] == 0xBB && buf[a + 2] == 0xBF {
            a += 3; // BOM
        }
        // The first line of the tail chunk may be cut: skipped.
        if e > a && !(s == 0 && truncated) {
            let line: Vec<u16> = String::from_utf8_lossy(&buf[a..e])
                .encode_utf16()
                .take(399)
                .collect();
            let k = NT_N_NOTES.get() as usize;
            let mut tm = [0u16; 20];
            let mut txt_from = 0usize;
            if line.len() >= 18
                && line[4] == '-' as u16
                && line[10] == ' ' as u16
                && line[16] == ' ' as u16
                && line[17] == ' ' as u16
            {
                if line[..10] == today[..] {
                    // Today: "18:30".
                    tm[..5].copy_from_slice(&line[11..16]);
                } else {
                    // Otherwise: "06/11".
                    tm[..5].copy_from_slice(&[line[8], line[9], '/' as u16, line[5], line[6]]);
                }
                txt_from = 18;
            }
            NT_NOTE_T.borrow_mut()[k] = tm;
            let txt = &line[txt_from..];
            if txt.first().copied().unwrap_or(0) != 0 {
                let m = txt.len().min(159);
                let mut row = [0u16; 160];
                row[..m].copy_from_slice(&txt[..m]);
                NT_NOTES.borrow_mut()[k] = row;
                NT_N_NOTES.set(k as i32 + 1);
            }
        }
        end = s;
        if s == 0 {
            break;
        }
    }
}

/// Index of note currently being edited in the Quick Note box (`-1` = adding a new note).
static NT_NOTE_EDIT_IDX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

fn nt_note_save() -> bool {
    let note: [u16; 301] = *NT_NOTE.borrow();
    let mut b = 0usize;
    let mut e = NT_NOTE_LEN.get().clamp(0, 300) as usize;
    while b < e && note[b] == ' ' as u16 {
        b += 1;
    }
    while e > b && note[e - 1] == ' ' as u16 {
        e -= 1;
    }
    if e <= b {
        return false;
    }
    let text = String::from_utf16_lossy(&note[b..e]);
    let edit_idx = NT_NOTE_EDIT_IDX.replace(-1);
    let ok = if edit_idx >= 0 {
        note_update_recent(&nt_note_path(), edit_idx as usize, &text).is_ok()
    } else {
        note_append(&nt_note_path(), &text).is_ok()
    };
    if !ok {
        return false;
    }
    NT_NOTE.borrow_mut()[0] = 0;
    NT_NOTE_LEN.set(0);
    NT_SAVED.set(nt_tick64());
    nt_notes_load();
    true
}

/// Delete the `recent_idx`-th newest non-empty line (0 = newest) from `notes.txt`.
pub fn note_delete_recent(path: &std::path::Path, recent_idx: usize) -> Result<(), String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let body = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let mut lines: Vec<String> = body.lines().filter(|l| !l.trim().is_empty()).map(|s| s.to_string()).collect();
    if recent_idx >= lines.len() {
        return Ok(());
    }
    let target = lines.len() - 1 - recent_idx;
    lines.remove(target);
    let mut out = String::from("\u{FEFF}");
    for l in lines {
        out.push_str(&l);
        out.push_str("\r\n");
    }
    std::fs::write(path, out.as_bytes()).map_err(|e| e.to_string())
}

/// Replace the `recent_idx`-th newest non-empty line in `notes.txt` with `new_text`.
pub fn note_update_recent(path: &std::path::Path, recent_idx: usize, new_text: &str) -> Result<(), String> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let body = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let mut lines: Vec<String> = body.lines().filter(|l| !l.trim().is_empty()).map(|s| s.to_string()).collect();
    let st = nt_local_time();
    let fresh = format!("{:04}-{:02}-{:02} {:02}.{:02}  {}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, new_text);
    if recent_idx < lines.len() {
        let target = lines.len() - 1 - recent_idx;
        lines[target] = fresh;
    } else {
        lines.push(fresh);
    }
    let mut out = String::from("\u{FEFF}");
    for l in lines {
        out.push_str(&l);
        out.push_str("\r\n");
    }
    std::fs::write(path, out.as_bytes()).map_err(|e| e.to_string())
}

/// Clear all saved quick notes cleanly (keeps a valid UTF-8 BOM file).
pub fn note_clear_all(path: &std::path::Path) -> Result<(), String> {
    std::fs::write(path, b"\xEF\xBB\xBF").map_err(|e| e.to_string())
}

/// Add one line with the time to the quick notes file.
pub fn note_append(path: &std::path::Path, text: &str) -> Result<(), String> {
    let st = nt_local_time();
    let line = format!("{:04}-{:02}-{:02} {:02}.{:02}  {}\r\n", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, text);
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
    if f.metadata().is_ok_and(|m| m.len() == 0) {
        // New file: BOM so Notepad reads UTF-8.
        let _ = f.write_all(&[0xEF, 0xBB, 0xBF]);
    }
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

fn nt_copy(s: &str) {
    let wide = to_wide_z(s); // with the NUL
    let bytes = wide.len() * 2;
    let wnd = NT_WND.get();
    // SAFETY: clipboard and global memory. After SetClipboardData succeeds, the system owns the memory.
    unsafe {
        if OpenClipboard(Some(wnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let p = GlobalLock(g);
            let locked = !p.is_null();
            if locked {
                std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, p as *mut u8, bytes);
                let _ = GlobalUnlock(g);
            }
            if !locked || SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))).is_err() {
                let _ = GlobalFree(Some(g));
            }
        }
        let _ = CloseClipboard();
    }
}

// ---------------------------------------------------------------- media: track position (GSMTC timeline)
// Replaces IMediaTimeline in the source: GSMTC gives a TimeSpan (Duration) and a DateTime (UniversalTime), both 100 ns.
fn nt_filetime_now() -> i64 {
    // SAFETY: GetSystemTimeAsFileTime has no arguments; it only reads the system clock.
    let ft = unsafe { GetSystemTimeAsFileTime() };
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

// Position and duration in seconds; the position is extrapolated from the last update time while playing.
fn nt_timeline(pos: &mut i32, dur: &mut i32) -> bool {
    *pos = 0;
    *dur = 0;
    // 2026-11-15: the timeline is sent by the GSMTC worker (media_worker.rs) into MEDIA; no WinRT calls on the UI thread.
    let (has, status, s0, e0, p0, u0) = {
        let m = MEDIA.borrow();
        (m.has, m.status, m.tl_start, m.tl_end, m.tl_pos, m.tl_upd)
    };
    if !has || e0 - s0 <= 10_000_000 {
        return false;
    }
    let mut ps = (p0 - s0) as f64 / 1e7;
    if status == 4 && u0 > 0 {
        let el = (nt_filetime_now() - u0) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    *dur = ((e0 - s0) / 10_000_000) as i32;
    *pos = if ps < 0.0 {
        0
    } else if ps > *dur as f64 {
        *dur
    } else {
        ps as i32
    };
    true
}

fn nt_has_media() -> bool {
    let m = MEDIA.borrow();
    m.has && (m.title[0] != 0 || m.artist[0] != 0)
}

// Playback position in ms, extrapolated like nt_timeline (used by lyrics).
fn nt_pos_ms() -> i64 {
    let (has, status, s0, p0, u0) = {
        let m = MEDIA.borrow();
        (m.has, m.status, m.tl_start, m.tl_pos, m.tl_upd)
    };
    if !has {
        return 0;
    }
    let mut ps = (p0 - s0) as f64 / 1e7;
    if status == 4 && u0 > 0 {
        let el = (nt_filetime_now() - u0) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    (ps * 1000.0).max(0.0) as i64
}

// Lyrics for the current position (lyrics.rs). None when lyrics are off, there is no media, or not available yet.
fn nt_lyric_line() -> Option<String> {
    if !NOTCH_LYRICS.get() || !nt_has_media() {
        return None;
    }
    let k = super::lyrics::key(&nt_wstr(&MEDIA.borrow().artist), &nt_wstr(&MEDIA.borrow().title));
    super::lyrics::line(&k, nt_pos_ms()).filter(|l| !l.trim().is_empty())
}

// Request lyrics for the song in MEDIA; non-blocking (search runs on a background thread, see lyrics.rs).
fn nt_lyr_want() {
    let (a, t, d) = {
        let m = MEDIA.borrow();
        (nt_wstr(&m.artist), nt_wstr(&m.title), (m.tl_end - m.tl_start) / 10_000_000)
    };
    super::lyrics::want(&a, &t, d as i32);
}

/// The idle line is always visible (notchalways=1), except over full-screen video/games.
fn nt_always() -> bool {
    NOTCH_ALWAYS.get() && NT_FS_MODE.get() == 0
}

// Media is playing (status 4), or paused (status 5) as long as NT_PAUSE_MS has not passed.
// "Notifications only" full screen: the media island does not appear at all.
fn nt_live_on() -> bool {
    if nt_fs_quiet() || !(NOTCH_HUD.get() && NOTCH_LIVE.get() && nt_has_media()) {
        return false;
    }
    match MEDIA.borrow().status {
        4 => true,
        5 => nt_tick64().wrapping_sub(NT_PAUSE_T0.get()) < NT_PAUSE_MS,
        _ => false,
    }
}

// Persistent compact island (only when notchcompact=1): media playing and not expanded by hover or peek.
// Default: the full media island (title, artist, controls) whenever there is media, via the non-compact branch in nt_target.
fn nt_compact() -> bool {
    NOTCH_COMPACT.get() && nt_live_on() && !NT_HOVER_PEEK.get() && !NT_FULL.get() && !NT_DROP_HOVER.get() && !NT_DROP_PEEK.get()
}

// States that may accept hover to expand the island. The idle line does not: only the screen edge or a click opens it.
fn nt_can_hover() -> bool {
    NT_STATE.get() == NT_PEEK && !NT_HOVER_PEEK.get()
}

// ---------------------------------------------------------------- alerts and notifications through the notch

/// HUD_MSG message glyph in red (network warnings, etc.). Reset on every nt_set_msg.
static NT_ALERT_RED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// One Windows / NectarLink notification redirected to the notch (notif_worker.rs).
#[derive(Clone, Default)]
pub struct NtNotif {
    pub app: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub aumid: String,
    pub key: String,
    pub time: String,
    pub t: u64,
}

static NT_NOTIF_CUR: SyncCell<RefCell<Option<NtNotif>>> = SyncCell::new(RefCell::new(None));
static NT_NOTIF_Q: SyncCell<RefCell<std::collections::VecDeque<NtNotif>>> =
    SyncCell::new(RefCell::new(std::collections::VecDeque::new()));
static NT_NOTIF_SCROLL: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_NOTIF_MAX_SCROLL: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_NOTIF_EXPANDED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static NT_NOTIF_LAST_CLICK: SyncCell<Cell<(u64, u64)>> = SyncCell::new(Cell::new((0, 0)));
static NT_NOTIF_COPIED: SyncCell<Cell<(u64, u64)>> = SyncCell::new(Cell::new((0, 0)));
static NT_NOTIF_VIS: SyncCell<RefCell<Vec<u64>>> = SyncCell::new(RefCell::new(Vec::new()));
const NT_NOTIF_MS: u32 = 5500;

fn nt_notif_wheel(delta: i32) {
    let max_sc = NT_NOTIF_MAX_SCROLL.get();
    if max_sc <= 0.5 {
        return;
    }
    let step = -(delta as f32 / 120.0) * sf(48.0);
    NT_NOTIF_SCROLL.set((NT_NOTIF_SCROLL.get() + step).clamp(0.0, max_sc));
    nt_inval();
}

/// The icon of the program a message is about.
static NT_MSG_APP: SyncCell<RefCell<Option<Icon>>> = SyncCell::new(RefCell::new(None));

/// One-line message in the island: `glyph` 0 = info icon, `red` = red glyph (warning).
/// Does not override a notification that is showing; not shown in full screen (NT_SHOWN false).
pub fn notch_alert(text: &str, glyph: u16, red: bool, ms: u32) {
    if NOTCH_HUD.get() && NT_WND.get().0.is_null() {
        return super::popups::message(text, glyph, red, ms);
    }
    if !NOTCH_HUD.get() || NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return;
    }
    if NT_STATE.get() == NT_HUD && NT_HUD_KIND.get() == HUD_NOTIF {
        return;
    }
    nt_set_msg(text);
    *NT_MSG_APP.borrow_mut() = super::starting::program_of(text).and_then(|p| icon_from_exe_file(&p, 64)).map(|src| {
        let mut i = Icon::new();
        i.src = Some(src);
        i
    });
    NT_ALERT_RED.set(red);
    NT_MSG_WARN.set(false);
    NT_MSG_GLYPH.set(glyph);
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, ms);
    }
}

/// A sound of the chosen theme (`[shell] sounds`). true = it was played, or there shall be none.
fn nt_sound(what: &str) -> bool {
    use super::core_c1::{ini_int, ini_string};
    use std::sync::atomic::{AtomicU64, Ordering};
    let theme = ini_string("shell", "sounds", "windows", 16);
    if theme == "none" || theme == "windows" {
        return true;
    }
    // Debounce charger/battery status chimes so smart-charging fluctuation never loops tones.
    static LAST_SYS_TONE: AtomicU64 = AtomicU64::new(0);
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let prev = LAST_SYS_TONE.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 4000 {
        return true;
    }
    LAST_SYS_TONE.store(now, Ordering::Relaxed);
    !crate::shell::qs_ops::dnd_is_on() && crate::tones::desktop(&theme, what, ini_int("shell", "soundvol", 60).clamp(0, 100) as u32)
}

fn play_notif_sound(app: &str, title: &str) {
    use super::core_c1::{ini_int, ini_string};
    use std::sync::atomic::{AtomicU64, Ordering};
    if ini_int("shell", "notifsound", 1) == 0 || crate::shell::qs_ops::dnd_is_on() {
        return;
    }
    // Never chime during the first 5 seconds after shell startup/restart.
    static START_TICK: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let started = *START_TICK.get_or_init(|| now);
    if now.saturating_sub(started) < 5000 {
        return;
    }
    // Respect fullscreen games / presentation / busy Focus Assist state.
    if let Ok(q) = unsafe { windows::Win32::UI::Shell::SHQueryUserNotificationState() } {
        use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP};
        if q != QUNS_ACCEPTS_NOTIFICATIONS && q != QUNS_APP {
            return;
        }
    }
    static LAST_CHIME: AtomicU64 = AtomicU64::new(0);
    let prev = LAST_CHIME.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 1500 {
        return;
    }
    LAST_CHIME.store(now, Ordering::Relaxed);
    let cat = crate::tones::classify_notif_category(app, title);
    let key = match cat {
        "msg" => "notifsound_msg",
        "mail" => "notifsound_mail",
        "alert" => "notifsound_alert",
        _ => "notifsound_general",
    };
    let theme = ini_string("shell", "sounds", "windows", 16);
    let choice = ini_string("shell", key, "default", 32);
    // When using the native Windows sound scheme with default notification sound, let Windows play
    // each notification's own sound (or remain silent for silent toasts) without a duplicate synthetic chime.
    if (choice == "default" || choice == "windows") && theme == "windows" {
        return;
    }
    let custom = ini_string("shell", "notifsound_custom", "", 520);
    let vol = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
    let _ = crate::tones::play_notification(&choice, &custom, &theme, cat, vol, false);
}

fn nt_notif_show(n: NtNotif) {
    *NT_NOTIF_CUR.borrow_mut() = Some(n);
    NT_HUD_KIND.set(HUD_NOTIF);
    nt_show_temp(NT_HUD, NT_NOTIF_MS);
}

/// New Windows notification. Goes into history; plays notification chime; shown as a card in the island.
pub fn notch_notify(n: NtNotif) {
    play_notif_sound(&n.app, &n.title);
    notch_show_notif(n);
}

/// Shows a notification card without the chime, for in-island messages such as a missing app.
pub fn notch_show_notif(n: NtNotif) {
    if super::popups::cards() || !NOTCH_ON.get() || NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return super::popups::card(n);
    }
    let st = NT_STATE.get();
    if st == NT_OPEN {
        nt_inval();
        return;
    }
    if st == NT_HUD && NT_HUD_KIND.get() == HUD_NOTIF {
        let mut q = NT_NOTIF_Q.borrow_mut();
        if q.len() < 6 {
            q.push_back(n);
        }
        return;
    }
    nt_notif_show(n);
}

/// Called when the HUD ends: show the next notification if any. true = something was shown.
fn nt_notif_next() -> bool {
    let next = NT_NOTIF_Q.borrow_mut().pop_front();
    match next {
        Some(n) => {
            nt_notif_show(n);
            true
        }
        None => false,
    }
}

/// Icons of the apps that sent notifications, by AUMID. An empty icon = there is none; it is not looked up again.
static NT_APP_ICONS: SyncCell<RefCell<Vec<(String, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Draw the icon of `aumid` in a square at (x, y). False when the app has none.
pub(crate) fn nt_app_icon(aumid: &str, x: f32, y: f32, size: f32) -> bool {
    if aumid.is_empty() || super::compat::balloon_parse(aumid).is_some() {
        return false;
    }
    let at = NT_APP_ICONS.borrow().iter().position(|i| i.0 == aumid);
    let at = at.unwrap_or_else(|| {
        let mut ic = Icon::new();
        // No borrow held: reading an icon can deliver messages.
        ic.src = icon_from_parsing_name(&format!("shell:AppsFolder\\{aumid}"), s(40.0));
        let mut v = NT_APP_ICONS.borrow_mut();
        if v.len() >= 40 {
            let mut old = v.remove(0).1;
            icon_free(&mut old);
        }
        v.push((aumid.to_string(), ic));
        v.len() - 1
    });
    let mut v = NT_APP_ICONS.borrow_mut();
    let ic = &mut v[at].1;
    if ic.src.is_none() {
        return false;
    }
    draw_icon_at(ic, x, y, size, 1.0);
    true
}

/// Notification card: icon circle, app name, timestamp, title, body, and interactive dismiss `×`.
fn nt_draw_notif(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cur = NT_NOTIF_CUR.borrow().clone();
    let Some(n) = cur else {
        return;
    };
    let cx = sf(34.0);
    let cy = h * 0.5;
    let x_sz = sf(22.0);
    let xl = w - sf(12.0) - x_sz;
    let xt = (h - x_sz) * 0.5;
    nt_hit(0.0, 0.0, xl - sf(4.0), h, NI_NOTIF);
    nt_hit(xl, xt, xl + x_sz, xt + x_sz, NI_NOTIF_HUD_X);

    if !nt_app_icon(&n.aumid, cx - sf(17.0), cy - sf(17.0), sf(34.0)) {
        fill_rr(cx - sf(18.0), cy - sf(18.0), cx + sf(18.0), cy + sf(18.0), sf(12.0), p.accent_soft, 1.0);
        glyph(0xEA8F, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), p.accent_ink, 1.0);
    }
    let tx = sf(62.0);
    let r = xl - sf(8.0);
    let src = super::notif_worker::clean_source_label(&n.app, &n.aumid, &n.source);
    let app = if !n.app.is_empty() && !src.eq_ignore_ascii_case(&n.app) {
        format!("{} \u{00B7} {}", n.app, src)
    } else if !n.app.is_empty() {
        n.app.clone()
    } else {
        src
    };
    let when = super::notif_worker::format_notif_when(&n.time, n.t);
    let aw = measure_text(&when, TF_XS.borrow().as_ref());
    text(&app, TF_XS.borrow().as_ref(), tx, sf(10.0), r - aw - sf(8.0), sf(27.0), p.sub, 1.0);
    nt_text_r(&when, TF_XS.borrow().as_ref(), r, sf(10.0), sf(27.0), p.sub);
    let title = if n.title.is_empty() { app.clone() } else { n.title.clone() };
    text(crate::lang::keep(&title), TF_BS.borrow().as_ref(), tx, sf(26.0), r, sf(46.0), p.text, 1.0);
    if !n.body.is_empty() {
        text(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), tx, sf(45.0), r, sf(63.0), p.sub, 1.0);
    }
    let hot_x = NT_HOV.get() == NI_NOTIF_HUD_X;
    if hot_x {
        fill_rr(xl, xt, xl + x_sz, xt + x_sz, sf(11.0), p.hover, 1.0);
    }
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), xl + x_sz * 0.5, xt + x_sz * 0.5, sf(7.0), if hot_x { p.text } else { p.sub }, 1.0);
}

fn nt_notif_row_h(n: &super::notif_worker::NotifRecord, expanded: bool, text_w: f32) -> f32 {
    if !expanded {
        return sf(34.0);
    }
    let title_h = if n.title.is_empty() {
        0.0
    } else {
        super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(16.0), sf(40.0))
    };
    let body_h = if n.body.is_empty() {
        0.0
    } else {
        super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(76.0))
    };
    (sf(30.0) + title_h + if body_h > 0.0 { body_h + sf(4.0) } else { 0.0 } + sf(32.0)).clamp(sf(98.0), sf(186.0))
}

/// Scrollable interactive notification list in the open notch:
/// single-click expands wider/taller with full message + Open/Copy/Delete pills,
/// double-click opens the app immediately, clickable App·Source badge opens source directly!
fn nt_notif_list(l: f32, t: f32, r: f32, b: f32, allow_expand: bool) -> bool {
    let p = *PALETTE.borrow();
    let list = super::notif_worker::recent_notifications();
    NT_NOTIF_VIS.borrow_mut().clear();
    if list.is_empty() {
        NT_NOTIF_SCROLL.set(0.0);
        NT_NOTIF_MAX_SCROLL.set(0.0);
        return false;
    }
    let exp_id = if allow_expand { NT_NOTIF_EXPANDED.get() } else { 0 };
    let vp_h = (b - t).max(sf(32.0));
    let gap = sf(4.0);
    let text_w = (r - l - sf(28.0)).max(sf(160.0));
    let heights: Vec<f32> = list
        .iter()
        .map(|n| nt_notif_row_h(n, exp_id != 0 && n.id == exp_id, text_w))
        .collect();
    let total_h: f32 = heights.iter().sum::<f32>() + gap * heights.len().saturating_sub(1) as f32;
    let max_scroll = if allow_expand { (total_h - vp_h).max(0.0) } else { 0.0 };
    if allow_expand {
        NT_NOTIF_MAX_SCROLL.set(max_scroll);
    }
    let scroll = if allow_expand {
        let sc = NT_NOTIF_SCROLL.get().clamp(0.0, max_scroll);
        NT_NOTIF_SCROLL.set(sc);
        sc
    } else {
        0.0
    };
    let has_sb = allow_expand && max_scroll > 1.0;
    let cr = if has_sb { r - sf(9.0) } else { r };

    {
        let rt_g = RT.borrow();
        if let Some(rt) = rt_g.as_ref() {
            unsafe {
                rt.PushAxisAlignedClip(
                    &rf(l - sf(4.0), t, r + sf(4.0), b),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
            }
        }
    }

    let hov = NT_HOV.get();
    let now_ms = nt_tick64();
    let (copied_id, copied_t) = NT_NOTIF_COPIED.get();
    let nl_accent = rgba(56, 189, 248, 1.0);
    let del_red = rgba(248, 113, 113, 1.0);
    let white = rgba(255, 255, 255, 1.0);
    let mut cur_y = t - scroll;
    let mut vis: Vec<u64> = Vec::new();

    for (i, n) in list.iter().enumerate() {
        let rh = heights[i];
        let y = cur_y;
        let row_b = y + rh;
        cur_y = row_b + gap;
        if row_b <= t || y >= b {
            continue;
        }
        if vis.len() >= NT_NOTIF_VIS_MAX {
            break;
        }
        let slot = vis.len() as i32;
        vis.push(n.id);

        let exp = exp_id != 0 && n.id == exp_id;
        let row_id = NI_NOTIF_ROW + slot;
        let src_id = NI_NOTIF_SRC + slot;
        let open_id = NI_NOTIF_OPEN + slot;
        let copy_id = NI_NOTIF_COPY + slot;
        let del_id = NI_NOTIF_DISMISS + slot;
        let is_hot = hov == row_id || hov == src_id || hov == open_id || hov == copy_id || hov == del_id;
        let bar_col = if n.nl_source { nl_accent } else { p.accent };

        let hit_t = y.max(t);
        let hit_b = row_b.min(b);
        if exp {
            let bg = if LIGHT.get() { rgba(0, 0, 0, 0.05) } else { rgba(255, 255, 255, 0.07) };
            bt_card(l - sf(2.0), y, cr + sf(2.0), row_b, sf(9.0), &bg, &bar_col, 1.0);
        } else if is_hot {
            fill_rr(l - sf(2.0), y, cr + sf(2.0), row_b, sf(7.0), p.hover, 1.0);
        }
        fill_rr(l + sf(2.0), y + sf(6.0), l + sf(5.0), row_b - sf(6.0), sf(1.5), bar_col, 1.0);
        if hit_b > hit_t {
            nt_hit(l - sf(2.0), hit_t, cr + sf(2.0), hit_b, row_id);
        }

        let src_label = super::notif_worker::clean_source_label(&n.app, &n.aumid, &n.source);
        let app_src = if !n.app.is_empty() && !src_label.eq_ignore_ascii_case(&n.app) {
            format!("{} \u{00B7} {}", n.app, src_label)
        } else if !n.app.is_empty() {
            n.app.clone()
        } else {
            src_label.clone()
        };
        let when = super::notif_worker::format_notif_when(&n.time, n.tick_ms);
        let tw = measure_text(&when, TF_XS.borrow().as_ref()).min(sf(96.0));
        let x_sz = sf(20.0);
        let x_l = cr - x_sz;
        let time_r = if exp { cr - sf(6.0) } else { x_l - sf(6.0) };

        let icon_y = if exp { y + sf(5.0) } else { y + (rh - sf(18.0)) * 0.5 };
        let has_icon = nt_app_icon(&n.aumid, l + sf(10.0), icon_y, sf(18.0));
        let badge_l = l + if has_icon { sf(34.0) } else { sf(10.0) };
        let badge_txt = format!("{app_src} \u{2197}");
        let badge_max_w = ((time_r - tw - badge_l - sf(8.0)).max(sf(56.0))).min(if exp { sf(260.0) } else { sf(160.0) });
        let bw = (measure_text(&badge_txt, TF_XS.borrow().as_ref()) + sf(10.0)).min(badge_max_w).max(sf(44.0));
        let badge_t = if exp { y + sf(5.0) } else { y + (rh - sf(18.0)) * 0.5 };
        let badge_b = badge_t + sf(18.0);
        let badge_bg = D2D1_COLOR_F {
            r: bar_col.r,
            g: bar_col.g,
            b: bar_col.b,
            a: if hov == src_id { 0.30 } else { 0.17 },
        };
        fill_rr(badge_l, badge_t, badge_l + bw, badge_b, sf(6.0), badge_bg, 1.0);
        if badge_b > t && badge_t < b {
            nt_hit(badge_l, badge_t.max(t), badge_l + bw, badge_b.min(b), src_id);
        }
        text(&badge_txt, TF_XS.borrow().as_ref(), badge_l + sf(5.0), badge_t, badge_l + bw - sf(3.0), badge_b, bar_col, 1.0);

        if !exp {
            let line = if n.body.is_empty() {
                n.title.clone()
            } else if n.title.is_empty() {
                n.body.clone()
            } else {
                format!("{} \u{2014} {}", n.title, n.body)
            };
            let text_r = time_r - tw - sf(8.0);
            text(crate::lang::keep(&line), TF_XS.borrow().as_ref(), badge_l + bw + sf(8.0), y, text_r, row_b, p.text, 1.0);
            nt_text_r(&when, TF_XS.borrow().as_ref(), time_r, y, row_b, p.sub);
            let x_t = y + (rh - x_sz) * 0.5;
            if hov == del_id {
                fill_rr(x_l, x_t, cr, x_t + x_sz, sf(6.0), rgba(239, 68, 68, 0.24), 1.0);
            }
            glyph(
                0xE711,
                TF_GLYPH_SM.borrow().as_ref(),
                x_l + x_sz * 0.5,
                y + rh * 0.5,
                sf(6.5),
                if hov == del_id { del_red } else { p.sub },
                if is_hot { 1.0 } else { 0.65 },
            );
            if x_t + x_sz > t && x_t < b {
                nt_hit(x_l, x_t.max(t), cr + sf(2.0), (x_t + x_sz).min(b), del_id);
            }
        } else {
            nt_text_r(&when, TF_XS.borrow().as_ref(), time_r, badge_t, badge_b, p.sub);
            let mut ty = badge_b + sf(5.0);
            let tr = cr - sf(8.0);
            if !n.title.is_empty() {
                let th = super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), tr - badge_l).clamp(sf(16.0), sf(40.0));
                super::core_c1::text_wrap(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), badge_l, ty, tr, ty + th, p.text, 1.0);
                ty += th + sf(3.0);
            }
            if !n.body.is_empty() {
                let bh = (row_b - sf(32.0) - ty).max(sf(15.0));
                super::core_c1::text_wrap(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), badge_l, ty, tr, ty + bh, p.sub, 1.0);
            }
            // Expanded inline action bar: Open | Copy | Double-click hint | Delete
            let ab_b = row_b - sf(6.0);
            let ab_t = ab_b - sf(22.0);
            let mut ax = badge_l;
            let open_w = sf(62.0);
            fill_rr(ax, ab_t, ax + open_w, ab_b, sf(7.0), bar_col, if hov == open_id { 1.0 } else { 0.90 });
            if ab_b > t && ab_t < b {
                nt_hit(ax, ab_t.max(t), ax + open_w, ab_b.min(b), open_id);
            }
            wf_text_c("Open", TF_XS.borrow().as_ref(), ax + open_w * 0.5, ab_t, ab_b, &white);
            ax += open_w + sf(6.0);

            let is_copied = copied_id == n.id && now_ms.saturating_sub(copied_t) < 1600;
            let copy_w = sf(60.0);
            let copy_bg = if hov == copy_id { p.hover } else { p.chip };
            bt_card(ax, ab_t, ax + copy_w, ab_b, sf(7.0), &copy_bg, &p.line, 1.0);
            if ab_b > t && ab_t < b {
                nt_hit(ax, ab_t.max(t), ax + copy_w, ab_b.min(b), copy_id);
            }
            wf_text_c(if is_copied { "Copied" } else { "Copy" }, TF_XS.borrow().as_ref(), ax + copy_w * 0.5, ab_t, ab_b, if is_copied { &bar_col } else { &p.text });

            let del_w = sf(64.0);
            let del_l = tr - del_w;
            let del_bg = rgba(239, 68, 68, if hov == del_id { 0.32 } else { 0.18 });
            fill_rr(del_l, ab_t, tr, ab_b, sf(7.0), del_bg, 1.0);
            if ab_b > t && ab_t < b {
                nt_hit(del_l, ab_t.max(t), tr, ab_b.min(b), del_id);
            }
            wf_text_c("Delete", TF_XS.borrow().as_ref(), del_l + del_w * 0.5, ab_t, ab_b, &del_red);
        }
    }
    *NT_NOTIF_VIS.borrow_mut() = vis;

    {
        let rt_g = RT.borrow();
        if let Some(rt) = rt_g.as_ref() {
            unsafe { rt.PopAxisAlignedClip() };
        }
    }

    if has_sb {
        let sb_l = r - sf(4.5);
        let sb_r = r - sf(1.5);
        let max_th = (vp_h - sf(6.0)).max(sf(12.0));
        let min_th = sf(20.0).min(max_th);
        let thumb_h = ((vp_h / total_h) * vp_h).clamp(min_th, max_th);
        let frac = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_t = t + frac * (vp_h - thumb_h);
        fill_rr(sb_l, t, sb_r, b, sf(1.5), p.line, 0.45);
        fill_rr(sb_l, thumb_t, sb_r, thumb_t + thumb_h, sf(1.5), p.sub, 0.72);
    }
    true
}

/// Notifications tab in the open notch.
const NTT_NOTIF: i32 = 3;
const NI_NOTIF_CLEAR: i32 = 92;
const NI_NOTIF_CENTER: i32 = 93;

fn nt_notif_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let cnt = super::notif_worker::recent_notifications().len();
    let hdr = if cnt > 0 { format!("Notifications ({cnt})") } else { "Notifications".to_string() };
    text(&hdr, TF_SS.borrow().as_ref(), l + pad, t + pad, r - pad - sf(156.0), t + pad + sf(18.0), p.text, 1.0);
    nt_button(r - pad - sf(150.0), t + sf(8.0), r - pad - sf(78.0), t + sf(32.0), "Clear", NI_NOTIF_CLEAR, false);
    nt_button(r - pad - sf(72.0), t + sf(8.0), r - pad, t + sf(32.0), "Open", NI_NOTIF_CENTER, false);
    let top = t + sf(40.0);
    let bot = b - sf(8.0);
    if !nt_notif_list(l + pad, top, r - pad, bot, true) {
        let cy = (top + b) * 0.5;
        glyph(0xEA8F, TF_GLYPH_LG.borrow().as_ref(), (l + r) * 0.5, cy - sf(14.0), sf(14.0), p.sub, 1.0);
        wf_text_c("No notifications yet", TF_S.borrow().as_ref(), (l + r) * 0.5, cy + sf(6.0), cy + sf(24.0), &p.sub);
    }
}

fn nt_open_notif_source(app: &str, aumid: &str, source: &str) {
    nt_close(false);
    if !super::notif_worker::open_notification_source(app, aumid, source) {
        notch_missing_app(app);
    }
}

/// Silent in-island message shown when a notification's source app cannot be found.
pub fn notch_missing_app(app: &str) {
    notch_show_notif(NtNotif {
        app: app.trim().to_string(),
        source: String::new(),
        title: "This app is no longer installed".to_string(),
        body: String::new(),
        aumid: String::new(),
        key: String::new(),
        time: String::new(),
        t: 0,
    });
}

/// Calendar tab in the open notch: clean native monthly calendar + local agenda (no Google/Outlook/iCloud clutter).
const NTT_CAL: i32 = 4;
const NI_CAL_SYNC: i32 = 120;
const NI_CAL_FEEDS: i32 = 121;
const NI_CAL_EV: i32 = 122; // 122..125 (up to 4 upcoming rows)
const NI_CAL_PREV: i32 = 126;
const NI_CAL_NEXT: i32 = 127;
const NI_CAL_TODAY: i32 = 128;

static NT_CAL_URLS: SyncCell<RefCell<[String; 4]>> = SyncCell::new(RefCell::new([
    String::new(),
    String::new(),
    String::new(),
    String::new(),
]));
/// Month offset from current month (`0` = current month).
static NT_CAL_OFFSET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

fn nt_cal_tab(l: f32, t: f32, r: f32, b: f32) {
    use crate::cal_logic::{w12_month_grid, W12Day};
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let st = unsafe { GetLocalTime() };
    let today_y = st.wYear as i32;
    let today_m = st.wMonth as i32;
    let today_d = st.wDay as i32;

    let off = NT_CAL_OFFSET.get();
    let total_m = today_y * 12 + (today_m - 1) + off;
    let view_y = total_m.div_euclid(12);
    let view_m = total_m.rem_euclid(12) + 1;

    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    const WDAYS_FULL: [&str; 7] = [
        "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
    ];
    const WDAYS_SH: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

    let split_x = l + (r - l) * 0.52;
    fill_rr(split_x, t + pad, split_x + sf(1.0), b - pad, 0.0, p.line, 0.85);

    // ---- LEFT COLUMN: Native Monthly Calendar Grid ----
    let cl0 = l + pad;
    let cl1 = split_x - pad;
    let hdr_b = t + sf(32.0);
    let mon_lbl = format!("{} {}", MONTHS[(view_m - 1).clamp(0, 11) as usize], view_y);
    text(&mon_lbl, TF_BS.borrow().as_ref(), cl0, t + sf(9.0), cl1 - sf(92.0), hdr_b, p.text, 1.0);

    // Compact month controls: < | Today | >
    let nav_h = sf(22.0);
    let nav_t = t + sf(10.0);
    let nav_b = nav_t + nav_h;
    let nx_r = cl1;
    let nx_l = nx_r - sf(22.0);
    let td_r = nx_l - sf(4.0);
    let td_l = td_r - sf(42.0);
    let pv_r = td_l - sf(4.0);
    let pv_l = pv_r - sf(22.0);
    for (x0, x1, lbl, id) in [
        (pv_l, pv_r, "\u{2039}", NI_CAL_PREV),
        (td_l, td_r, "Today", NI_CAL_TODAY),
        (nx_l, nx_r, "\u{203A}", NI_CAL_NEXT),
    ] {
        bt_card(x0, nav_t, x1, nav_b, sf(7.0), &p.chip, &p.line, 0.9);
        nt_hover(x0, nav_t, x1, nav_b, sf(7.0), id);
        wf_text_c(lbl, TF_XS.borrow().as_ref(), (x0 + x1) * 0.5, nav_t, nav_b, &p.text);
    }

    // Weekday header row
    let gw = cl1 - cl0;
    let col_w = gw / 7.0;
    let wd_t = hdr_b + sf(4.0);
    let wd_b = wd_t + sf(16.0);
    for (ci, wd) in WDAYS_SH.iter().enumerate() {
        let cx = cl0 + (ci as f32 + 0.5) * col_w;
        wf_text_c(wd, TF_XS.borrow().as_ref(), cx, wd_t, wd_b, &p.sub);
    }

    // 6-row Gregorian month grid (`first_dow = 6` -> Sunday first)
    let mut cells = [W12Day::default(); 42];
    w12_month_grid(view_y, view_m, 6, &mut cells);
    let grid_t = wd_b + sf(2.0);
    let grid_b = b - sf(8.0);
    let rows_needed = if cells[35].in_month { 6 } else { 5 };
    let row_h = ((grid_b - grid_t) / rows_needed as f32).max(sf(16.0));
    let white = rgba(255, 255, 255, 1.0);
    for row in 0..rows_needed {
        for col in 0..7 {
            let cell = cells[row * 7 + col];
            let cx = cl0 + (col as f32 + 0.5) * col_w;
            let ry0 = grid_t + row as f32 * row_h;
            let ry1 = ry0 + row_h;
            let cy = (ry0 + ry1) * 0.5;
            let is_today = cell.in_month && cell.y == today_y && cell.m == today_m && cell.d == today_d;
            if is_today {
                let rad = (row_h * 0.44).min(col_w * 0.42).max(sf(8.0));
                fill_rr(cx - rad, cy - rad, cx + rad, cy + rad, rad, p.accent, 1.0);
            }
            let d_txt = format!("{}", cell.d);
            let fg = if is_today {
                white
            } else if cell.in_month {
                p.text
            } else {
                p.sub
            };
            let op = if is_today || cell.in_month { 1.0 } else { 0.42 };
            let c_fg = D2D1_COLOR_F { a: fg.a * op, ..fg };
            wf_text_c(&d_txt, TF_XS.borrow().as_ref(), cx, ry0, ry1, &c_fg);
        }
    }

    // ---- RIGHT COLUMN: Today summary + Upcoming local / .ics agenda ----
    let rl0 = split_x + pad;
    let rl1 = r - pad;
    let today_str = format!(
        "{}, {} {}",
        WDAYS_FULL[(st.wDayOfWeek as usize).min(6)],
        MONTHS[(today_m - 1).clamp(0, 11) as usize],
        today_d
    );
    text(&today_str, TF_BS.borrow().as_ref(), rl0, t + sf(9.0), rl1, hdr_b, p.text, 1.0);

    {
        let mut urls = NT_CAL_URLS.borrow_mut();
        for u in urls.iter_mut() {
            u.clear();
        }
    }

    let list = super::cal_sync::upcoming_list(4);
    let ag_top = hdr_b + sf(8.0);
    if list.is_empty() {
        let cy = (ag_top + b - pad) * 0.5;
        let cx = (rl0 + rl1) * 0.5;
        glyph(0xE787, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(12.0), sf(13.0), p.sub, 0.8);
        wf_text_c("No upcoming events", TF_S.borrow().as_ref(), cx, cy + sf(6.0), cy + sf(24.0), &p.sub);
        return;
    }

    let ev_h = ((b - pad - ag_top) / 4.0).clamp(sf(24.0), sf(34.0));
    let mut urls = NT_CAL_URLS.borrow_mut();
    for (i, (ev, is_today)) in list.iter().enumerate() {
        let ry = ag_top + i as f32 * ev_h;
        let has_join = ev.meeting_url.is_some();
        if let Some(u) = &ev.meeting_url {
            urls[i] = u.clone();
            nt_hover(rl0 - sf(4.0), ry, rl1 + sf(4.0), ry + ev_h - sf(2.0), sf(8.0), NI_CAL_EV + i as i32);
        }
        fill_rr(rl0, ry + sf(4.0), rl0 + sf(3.0), ry + ev_h - sf(6.0), sf(1.5), if *is_today { p.accent } else { p.sub }, 1.0);
        let when = format!("{} \u{00B7} {}", if *is_today { "Today" } else { "Tomorrow" }, ev.time_label());
        let title_r = if has_join { rl1 - sf(48.0) } else { rl1 };
        let fitted = nt_fit(&ev.title, TF_XS.borrow().as_ref(), (title_r - rl0 - sf(10.0)).max(sf(40.0)));
        text(&fitted, TF_XS.borrow().as_ref(), rl0 + sf(9.0), ry, title_r, ry + ev_h * 0.55, p.text, 1.0);
        text(&when, TF_XS.borrow().as_ref(), rl0 + sf(9.0), ry + ev_h * 0.45, title_r, ry + ev_h - sf(2.0), p.sub, 0.85);
        if has_join {
            fill_rr(rl1 - sf(44.0), ry + sf(4.0), rl1, ry + ev_h - sf(6.0), sf(7.0), p.accent, 1.0);
            wf_text_c("Join", TF_XS.borrow().as_ref(), rl1 - sf(22.0), ry + sf(4.0), ry + ev_h - sf(6.0), &white);
        }
    }
}

