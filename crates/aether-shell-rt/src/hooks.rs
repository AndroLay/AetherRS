//! Runtime function-pointer dispatch & lean Win32 helpers decoupling standalone Ring 2 hosts
//! (`aetherisland.exe`, `aetherwidgets.exe`) from the full desktop shell (`core_c2..c4b`,
//! `start`, `qs`, `panel`, `hotkeys`, `overlay`, `snap`, `winx`).
//!
//! - `aethershell.exe` registers every full-shell hook in `core_c4b::w_win_main()` -> 100% identical behavior.
//! - `aetherisland.exe` registers only Island hooks -> LTO strips Taskbar, Start, QS, Overlay, Snap, Widgets.
//! - `aetherwidgets.exe` registers only Widgets hooks + lightweight widget pill renderer -> LTO strips Taskbar,
//!   Start, QS, Overlay, Snap, Notch, Notification Worker, Media Worker.
//!
//! Strictly ZERO static imports of full-shell modules (`core_c2..c4b`, `hotkeys`, `qs`, `panel`, `notch`, `widgets`).

use std::cell::Cell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, PostMessageW, SetForegroundWindow, ShowWindow, HMENU, SW_RESTORE, SW_SHOWNORMAL,
};

use super::core_c1::{s, set_timer};
use super::state::{
    DIR, EP_VOL, FILES_OWN, MSG, MUTE, SHELL_MODE, SMALL, T_CLOCK, WM_W12_VOLKEY,
};
use crate::reg;
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};

// ---------------------------------------------------------------------------
// Lean standalone-safe Win32 helpers (zero dependency on core_c2..c4b / qs / hotkeys)
// ---------------------------------------------------------------------------

/// True when Do Not Disturb is active (`HKCU\Software\AetherRS\DoNotDisturb != 0`).
#[inline]
pub fn dnd_is_on() -> bool {
    reg::get_dword(r"Software\AetherRS", "DoNotDisturb").unwrap_or(0) != 0
}

/// Height of the slim upper bar in "Top bar and dock" mode.
#[inline]
pub fn slim_h() -> i32 {
    s(if SMALL.get() { 32.0 } else { 38.0 } * (super::state::TOP_SIZE.get() as f32 / 100.0)).max(s(32.0))
}

/// High-contrast ink color (white or dark ink) over a colored accent fill.
#[inline]
pub fn on_accent(c: D2D1_COLOR_F) -> D2D1_COLOR_F {
    let lum = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    if lum > 0.52 {
        D2D1_COLOR_F { r: 0.08, g: 0.09, b: 0.12, a: 1.0 }
    } else {
        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
    }
}

/// Flip master audio mute via the already-attached `IAudioEndpointVolume`.
pub fn toggle_mute() {
    let ep = EP_VOL.borrow().clone();
    let Some(ep) = ep else { return };
    let m = unsafe { ep.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
    let _ = unsafe { ep.SetMute(!m, std::ptr::null()) };
    MUTE.set(!m);
}

/// Queue a volume key command to the shell message window.
#[inline]
pub fn vol_key_post(cmd: u32) {
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_W12_VOLKEY, WPARAM(cmd as usize), LPARAM(0)) };
}

/// Arm `T_CLOCK` to fire on the next second (if seconds shown) or next minute boundary.
pub fn arm_clock() {
    let st = unsafe { GetLocalTime() };
    if super::state::look_on(crate::bar_fields::Look::ClockSec) {
        let wait = (1000 - st.wMilliseconds as i32 + 25).max(50) as u32;
        set_timer(T_CLOCK, wait);
    } else {
        let ms = st.wSecond as i32 * 1000 + st.wMilliseconds as i32;
        set_timer(T_CLOCK, (60000 - ms + 30).max(50) as u32);
    }
}

/// Launch a file, URI, or command cleanly on a background worker via `ShellExecuteW`.
pub fn start_aside(target: &str, args: Option<String>, dir: Option<String>) {
    let target = target.to_string();
    let _ = std::thread::Builder::new()
        .name("aether-launch".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let verb = to_wide_z("open");
            let t = to_wide_z(&target);
            let a = args.as_deref().map(to_wide_z);
            let d = dir.as_deref().map(to_wide_z);
            unsafe {
                ShellExecuteW(
                    None,
                    pcw(&verb),
                    pcw(&t),
                    a.as_ref().map_or(PCWSTR::null(), |v| pcw(v)),
                    d.as_ref().map_or(PCWSTR::null(), |v| pcw(v)),
                    SW_SHOWNORMAL,
                );
            }
        });
}

/// Open AetherRS Settings (or Windows Settings fallback if not installed).
pub fn open_aether_settings(page: Option<&str>) {
    let exe = format!("{}\\aethersettings.exe", DIR.borrow());
    if std::path::Path::new(&exe).is_file() {
        start_aside(&exe, page.map(str::to_string), None);
    } else {
        shell_open("ms-settings:taskbar");
    }
}

/// Open `aetherfiles.exe` (when enabled) or `explorer.exe` for a folder path.
pub fn open_folder_window(path: &str) {
    let dir = DIR.borrow().clone();
    let args = (!path.is_empty()).then(|| format!("\"{path}\""));
    let own = format!("{dir}\\aetherfiles.exe");
    if FILES_OWN.get() && std::path::Path::new(&own).is_file() {
        start_aside(&own, args, Some(dir));
    } else if !SHELL_MODE.get() {
        start_aside("explorer.exe", args, None);
    }
}

/// Lightweight fallback `shell_open` used by standalone hosts (full shell overrides with `hotkeys::shell_open`).
fn default_shell_open(target: &str) {
    start_aside(target, None, None);
}

/// Lightweight fallback `activate_window` used by standalone hosts (full shell overrides with `core_c3::activate_window`).
fn default_activate_window(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

// ---------------------------------------------------------------------------
// Runtime dispatch hooks (set once at process startup; 0 overhead)
// ---------------------------------------------------------------------------

fn noop() {}
fn noop_hwnd(_: i32) -> HWND { HWND(std::ptr::null_mut()) }
fn noop_render(_: HWND, _: i32) {}
fn noop_pair() -> (i32, i32) { (0, 0) }
fn noop_bool() -> bool { false }
fn noop_phase() -> crate::focus::Phase { crate::focus::Phase::Work }
fn noop_i32() -> i32 { 0 }
fn noop_i32_neg() -> i32 { -1 }
fn noop_panel(_: i32, _: i32, _: i32) {}
fn noop_toast(_: &str, _: u16) {}
fn noop_str(_: &str) {}
fn noop_app_menu(_: HWND, _: POINT, _: i32) {}
fn noop_winx(_: Option<HWND>) {}
fn noop_rad(_: i32, _: bool) -> bool { false }
fn noop_set_i32(_: i32) {}
fn noop_bat(_: i32) -> bool { false }
fn noop_plug(_: bool, _: i32) {}
fn noop_focus_view() -> (i32, i32, i32) { (0, 0, 0) }
fn noop_stage(_: u32, _: LPARAM) {}
fn noop_balloon(_: &str) -> Option<bool> { None }
fn noop_printer(_: &str) -> bool { false }
fn noop_hwnd_bool(_: HWND) -> bool { false }
fn noop_progress() -> Vec<(HWND, u32, f32)> { Vec::new() }
fn noop_pid_str(_: u32) -> String { String::new() }
fn noop_bool_arg(_: bool) {}
fn noop_two_bools(_: bool, _: bool) {}
fn noop_pack_icon(_: &str, _: i32) -> Option<windows::Win32::Graphics::Imaging::IWICBitmapSource> { None }
fn noop_pack_frame(s: windows::Win32::Graphics::Imaging::IWICBitmapSource, _: i32) -> windows::Win32::Graphics::Imaging::IWICBitmapSource { s }
fn noop_opt_str() -> Option<String> { None }

/// Taskbar progress paused flag (mirrors `compat::TBPF_PAUSED`).
pub const TBPF_PAUSED: u32 = 8;

/// True when `id` is a synthetic tray-balloon notification AUMID (`"tray-balloon:..."`).
#[inline]
pub fn is_balloon_aumid(id: &str) -> bool {
    id.starts_with("tray-balloon:")
}

pub static H_SHELL_OPEN: SyncCell<Cell<fn(&str)>> = SyncCell::new(Cell::new(default_shell_open));
pub static H_ACTIVATE_WIN: SyncCell<Cell<fn(HWND)>> = SyncCell::new(Cell::new(default_activate_window));
pub static H_RELAYOUT: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_CREATE_PILL: SyncCell<Cell<fn(i32) -> HWND>> = SyncCell::new(Cell::new(noop_hwnd));
pub static H_RENDER_PILL: SyncCell<Cell<fn(HWND, i32)>> = SyncCell::new(Cell::new(noop_render));
pub static H_RESERVED: SyncCell<Cell<fn() -> (i32, i32)>> = SyncCell::new(Cell::new(noop_pair));
pub static H_RESERVED_SIDES: SyncCell<Cell<fn() -> (i32, i32)>> = SyncCell::new(Cell::new(noop_pair));
pub static H_BAR_H: SyncCell<Cell<fn() -> i32>> = SyncCell::new(Cell::new(noop_i32));
pub static H_MICA_LOAD: SyncCell<Cell<fn() -> bool>> = SyncCell::new(Cell::new(noop_bool));
pub static H_MEDIA_APPLY: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_PANEL_TOGGLE: SyncCell<Cell<fn(i32, i32, i32)>> = SyncCell::new(Cell::new(noop_panel));
pub static H_HK_TOAST: SyncCell<Cell<fn(&str, u16)>> = SyncCell::new(Cell::new(noop_toast));
pub static H_WALLAPPS_LIVE: SyncCell<Cell<fn() -> bool>> = SyncCell::new(Cell::new(noop_bool));
pub static H_ACTION_RUN: SyncCell<Cell<fn(&str)>> = SyncCell::new(Cell::new(noop_str));
pub static H_APP_MENU: SyncCell<Cell<fn(HWND, POINT, i32)>> = SyncCell::new(Cell::new(noop_app_menu));
pub static H_WINX_MENU: SyncCell<Cell<fn(Option<HWND>)>> = SyncCell::new(Cell::new(noop_winx));
pub static H_RAD_BT_GET: SyncCell<Cell<fn() -> i32>> = SyncCell::new(Cell::new(noop_i32_neg));
pub static H_RAD_START: SyncCell<Cell<fn(i32, bool) -> bool>> = SyncCell::new(Cell::new(noop_rad));
pub static H_TOGGLE_DARK: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_BAR_HIDE_GET: SyncCell<Cell<fn() -> i32>> = SyncCell::new(Cell::new(noop_i32));
pub static H_BAR_HIDE_SET: SyncCell<Cell<fn(i32)>> = SyncCell::new(Cell::new(noop_set_i32));
pub static H_KBD_SHOWN: SyncCell<Cell<fn() -> bool>> = SyncCell::new(Cell::new(noop_bool));
pub static H_BALLOON_CLICK: SyncCell<Cell<fn(&str) -> Option<bool>>> = SyncCell::new(Cell::new(noop_balloon));
pub static H_PRINTER_CLICK: SyncCell<Cell<fn(&str) -> bool>> = SyncCell::new(Cell::new(noop_printer));
pub static H_BUTTON_HIDDEN: SyncCell<Cell<fn(HWND) -> bool>> = SyncCell::new(Cell::new(noop_hwnd_bool));
pub static H_ALL_PROGRESS: SyncCell<Cell<fn() -> Vec<(HWND, u32, f32)>>> = SyncCell::new(Cell::new(noop_progress));
pub static H_PROGRAM_PATH: SyncCell<Cell<fn(u32) -> String>> = SyncCell::new(Cell::new(noop_pid_str));
pub static H_APP_NAME_OF: SyncCell<Cell<fn(u32) -> String>> = SyncCell::new(Cell::new(noop_pid_str));
pub static H_RELOAD_ICONS: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_POWER_SAVER_SET: SyncCell<Cell<fn(bool)>> = SyncCell::new(Cell::new(noop_bool_arg));
pub static H_WALL_FLAGS_SET: SyncCell<Cell<fn(bool, bool)>> = SyncCell::new(Cell::new(noop_two_bools));
pub static H_PACK_ICON: SyncCell<Cell<fn(&str, i32) -> Option<windows::Win32::Graphics::Imaging::IWICBitmapSource>>> = SyncCell::new(Cell::new(noop_pack_icon));
pub static H_PACK_FRAME: SyncCell<Cell<fn(windows::Win32::Graphics::Imaging::IWICBitmapSource, i32) -> windows::Win32::Graphics::Imaging::IWICBitmapSource>> = SyncCell::new(Cell::new(noop_pack_frame));
pub static H_DESK_MENU_CLOSE: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_SLIDESHOW_CURRENT: SyncCell<Cell<fn() -> Option<String>>> = SyncCell::new(Cell::new(noop_opt_str));

// Island hooks (registered by aethershell + aetherisland; no-op in aetherwidgets)
pub static H_NOTCH_PAGES_LOAD: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_NOTCH_MEDIA: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_NOTCH_INVAL: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_NOTCH_BAT_ALERT: SyncCell<Cell<fn(i32) -> bool>> = SyncCell::new(Cell::new(noop_bat));
pub static H_NOTCH_PLUG: SyncCell<Cell<fn(bool, i32)>> = SyncCell::new(Cell::new(noop_plug));
pub static H_NOTCH_ENTER_EDIT: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_NOTCH_OPEN_NOTIFS: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_FOCUS_VIEW: SyncCell<Cell<fn() -> (i32, i32, i32)>> = SyncCell::new(Cell::new(noop_focus_view));
pub static H_FOCUS_PHASE: SyncCell<Cell<fn() -> crate::focus::Phase>> = SyncCell::new(Cell::new(noop_phase));
pub static H_FOCUS_TOGGLE: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_FOCUS_RESET: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_FOCUS_END_DUE: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));

// Widgets hooks (registered by aethershell + aetherwidgets; no-op in aetherisland)
pub static H_WG_ON_SECOND: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_WG_SECOND_TIMER: SyncCell<Cell<fn()>> = SyncCell::new(Cell::new(noop));
pub static H_WG_STAGE_WATCH: SyncCell<Cell<fn(u32, LPARAM)>> = SyncCell::new(Cell::new(noop_stage));
pub static H_WG_TEMP: SyncCell<Cell<fn() -> f32>> = SyncCell::new(Cell::new(|| -1.0));
pub static H_BAT_HIST_NOTE: SyncCell<Cell<fn(i32, bool)>> = SyncCell::new(Cell::new(|_, _| {}));
pub static H_INVALIDATE_PILLS: SyncCell<Cell<fn(bool, bool)>> = SyncCell::new(Cell::new(standalone_invalidate_widget_pills));
pub static H_MAIN_MENU: SyncCell<Cell<fn(HWND, POINT, bool)>> = SyncCell::new(Cell::new(|_, _, _| {}));
pub static H_TRACK_MENU: SyncCell<Cell<fn(HMENU, HWND, POINT, bool) -> i32>> = SyncCell::new(Cell::new(standalone_track_menu));
pub static H_BAR_LIVE: SyncCell<Cell<fn(crate::bar_plan::Part) -> bool>> = SyncCell::new(Cell::new(|_| false));

/// Full-shell Taskbar layout/drawing callbacks used by `widgets/bar.rs` & `widgets/bar_edit.rs`.
/// Standalone `aetherwidgets.exe` keeps the no-op default so it never links `core_c2`/`core_c3`.
#[derive(Clone, Copy)]
pub struct TaskbarHooks {
    pub bar_on: fn(crate::bar_plan::Part) -> bool,
    pub tray_w: fn() -> f32,
    pub along: fn(i32, i32, i32) -> i32,
    pub side_of: fn(i32) -> i32,
    pub bar_side: fn() -> i32,
    pub second_edge: fn() -> Option<i32>,
    pub bar_part: fn(crate::bar_plan::Part, bool) -> Option<(i32, f32)>,
    pub hit_item: fn(i32, i32) -> i32,
    pub app_bar_set_pos: fn(),
    pub set_mode: fn(i32),
    pub start_anim: fn(),
    pub tip_hide: fn(),
    pub draw_net: fn(f32, f32),
    pub draw_task_view: fn(f32, f32, f32),
    /// The visible part of a taskbar window on the screen.
    pub bar_rect: fn(i32, &super::pill_state::Pill) -> windows::Win32::Foundation::RECT,
    /// Draws one part by itself, as it looks on the taskbar: (part, x, width, height).
    pub draw_part: fn(crate::bar_plan::Part, f32, f32, f32),
}

const NOOP_TB_HOOKS: TaskbarHooks = TaskbarHooks {
    bar_on: |_| false,
    tray_w: || 32.0,
    along: |_, x, _| x,
    side_of: |_| 0,
    bar_side: || 0,
    second_edge: || None,
    bar_part: |_, _| None,
    hit_item: |_, _| -1,
    app_bar_set_pos: || {},
    set_mode: |_| {},
    start_anim: || {},
    tip_hide: || {},
    draw_net: |_, _| {},
    draw_task_view: |_, _, _| {},
    bar_rect: |_, p| windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht },
    draw_part: |_, _, _, _| {},
};

pub static H_TB_HOOKS: SyncCell<Cell<TaskbarHooks>> = SyncCell::new(Cell::new(NOOP_TB_HOOKS));

fn standalone_invalidate_widget_pills(_bottom: bool, top: bool) {
    if !top {
        return;
    }
    let pills = super::pill_state::PILLS.borrow();
    for pi in (super::state::P_SYS as usize)..pills.len() {
        let h = pills[pi].h;
        if !h.0.is_null() {
            super::core_c1::w12_invalidate(h, None, false);
        }
    }
}

fn standalone_track_menu(m: HMENU, owner: HWND, pt: POINT, from_top: bool) -> i32 {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetForegroundWindow, TrackPopupMenuEx, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN,
    };
    let align = if from_top { TPM_TOPALIGN.0 } else { TPM_BOTTOMALIGN.0 };
    let fl = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_NONOTIFY.0 | TPM_LEFTALIGN.0 | align;
    unsafe {
        let _ = SetForegroundWindow(owner);
        TrackPopupMenuEx(m, fl, pt.x, pt.y, owner, None).0
    }
}

#[inline] pub fn shell_open(target: &str) { (H_SHELL_OPEN.get())(target); }
#[inline] pub fn activate_window(h: HWND) { (H_ACTIVATE_WIN.get())(h); }
#[inline] pub fn relayout() { (H_RELAYOUT.get())(); }
#[inline] pub fn create_pill(pi: i32) -> HWND { (H_CREATE_PILL.get())(pi) }
#[inline] pub fn render_pill(h: HWND, pi: i32) { (H_RENDER_PILL.get())(h, pi); }
#[inline] pub fn reserved() -> (i32, i32) { (H_RESERVED.get())() }
#[inline] pub fn reserved_sides() -> (i32, i32) { (H_RESERVED_SIDES.get())() }
#[inline] pub fn bar_h() -> i32 { (H_BAR_H.get())() }
#[inline] pub fn mica_load() -> bool { (H_MICA_LOAD.get())() }
#[inline] pub fn media_apply() { (H_MEDIA_APPLY.get())(); }
#[inline] pub fn panel_toggle(kind: i32, x: i32, y: i32) { (H_PANEL_TOGGLE.get())(kind, x, y); }
#[inline] pub fn hk_toast(msg: &str, glyph: u16) { (H_HK_TOAST.get())(msg, glyph); }
#[inline] pub fn wallapps_live_here() -> bool { (H_WALLAPPS_LIVE.get())() }
#[inline] pub fn action_run(cmd: &str) { (H_ACTION_RUN.get())(cmd); }
#[inline] pub fn app_menu(h: HWND, pt: POINT, idx: i32) { (H_APP_MENU.get())(h, pt, idx); }
#[inline] pub fn winx_menu(owner: Option<HWND>) { (H_WINX_MENU.get())(owner); }
#[inline] pub fn rad_bt_get() -> i32 { (H_RAD_BT_GET.get())() }
#[inline] pub fn rad_start(kind: i32, on: bool) -> bool { (H_RAD_START.get())(kind, on) }
#[inline] pub fn toggle_dark() { (H_TOGGLE_DARK.get())(); }
#[inline] pub fn bar_hide_get() -> i32 { (H_BAR_HIDE_GET.get())() }
#[inline] pub fn bar_hide_set(v: i32) { (H_BAR_HIDE_SET.get())(v); }
#[inline] pub fn kbd_shown() -> bool { (H_KBD_SHOWN.get())() }
#[inline] pub fn balloon_click(aumid: &str) -> Option<bool> { (H_BALLOON_CLICK.get())(aumid) }
#[inline] pub fn printer_click(aumid: &str) -> bool { (H_PRINTER_CLICK.get())(aumid) }

#[inline] pub fn notch_pages_load() { (H_NOTCH_PAGES_LOAD.get())(); }
#[inline] pub fn notch_media() { (H_NOTCH_MEDIA.get())(); }
#[inline] pub fn notch_invalidate() { (H_NOTCH_INVAL.get())(); }
#[inline] pub fn notch_battery_alert(lvl: i32) -> bool { (H_NOTCH_BAT_ALERT.get())(lvl) }
#[inline] pub fn notch_plug(ch: bool, lvl: i32) { (H_NOTCH_PLUG.get())(ch, lvl); }
#[inline] pub fn notch_enter_edit() { (H_NOTCH_ENTER_EDIT.get())(); }
#[inline] pub fn notch_open_notifications() { (H_NOTCH_OPEN_NOTIFS.get())(); }
#[inline] pub fn focus_view() -> (i32, i32, i32) { (H_FOCUS_VIEW.get())() }
#[inline] pub fn focus_phase() -> crate::focus::Phase { (H_FOCUS_PHASE.get())() }
#[inline] pub fn focus_toggle() { (H_FOCUS_TOGGLE.get())(); }
#[inline] pub fn focus_reset() { (H_FOCUS_RESET.get())(); }
#[inline] pub fn focus_end_if_due() { (H_FOCUS_END_DUE.get())(); }

#[inline] pub fn widgets_on_second() { (H_WG_ON_SECOND.get())(); }
#[inline] pub fn widgets_second_timer() { (H_WG_SECOND_TIMER.get())(); }
#[inline] pub fn widgets_stage_watch(m: u32, lp: LPARAM) { (H_WG_STAGE_WATCH.get())(m, lp); }
#[inline] pub fn widget_temp() -> f32 { (H_WG_TEMP.get())() }
#[inline] pub fn bat_hist_note(pct: i32, charging: bool) { (H_BAT_HIST_NOTE.get())(pct, charging); }
#[inline] pub fn invalidate_pills(bottom: bool, top: bool) { (H_INVALIDATE_PILLS.get())(bottom, top); }
#[inline] pub fn main_menu(owner: HWND, pt: POINT, from_top: bool) { (H_MAIN_MENU.get())(owner, pt, from_top); }
#[inline] pub fn track_menu(m: HMENU, owner: HWND, pt: POINT, from_top: bool) -> i32 { (H_TRACK_MENU.get())(m, owner, pt, from_top) }
#[inline] pub fn bar_live(p: crate::bar_plan::Part) -> bool { (H_BAR_LIVE.get())(p) }
#[inline] pub fn tb() -> TaskbarHooks { H_TB_HOOKS.get() }
#[inline] pub fn button_hidden(h: HWND) -> bool { (H_BUTTON_HIDDEN.get())(h) }
#[inline] pub fn all_progress() -> Vec<(HWND, u32, f32)> { (H_ALL_PROGRESS.get())() }
#[inline] pub fn program_path(pid: u32) -> String { (H_PROGRAM_PATH.get())(pid) }
#[inline] pub fn app_name_of(pid: u32) -> String { (H_APP_NAME_OF.get())(pid) }
#[inline] pub fn reload_icons() { (H_RELOAD_ICONS.get())(); }
#[inline] pub fn power_saver_set(on: bool) { (H_POWER_SAVER_SET.get())(on); }
#[inline] pub fn wall_flags_set(sync: bool, apps: bool) { (H_WALL_FLAGS_SET.get())(sync, apps); }
#[inline] pub fn pack_icon(name: &str, size: i32) -> Option<windows::Win32::Graphics::Imaging::IWICBitmapSource> { (H_PACK_ICON.get())(name, size) }
#[inline] pub fn pack_frame_fallback(s: windows::Win32::Graphics::Imaging::IWICBitmapSource, size: i32) -> windows::Win32::Graphics::Imaging::IWICBitmapSource { (H_PACK_FRAME.get())(s, size) }
#[inline] pub fn desk_menu_close() { (H_DESK_MENU_CLOSE.get())(); }
#[inline] pub fn slideshow_current() -> Option<String> { (H_SLIDESHOW_CURRENT.get())() }
