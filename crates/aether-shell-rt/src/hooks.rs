//! Runtime function-pointer dispatch & lean Win32 helpers decoupling standalone Ring 2 hosts
//! (`aetherisland.exe`, `aetherwidgets.exe`) from the full desktop shell (`features` and `shell` in
//! `aether-shell`).
//!
//! - `aethershell.exe` installs `SHELL_CALLS` (`shell/calls.rs`): every call has a real function.
//! - `aetherisland.exe` has only the notch's calls -> LTO strips Taskbar, Start, QS, Overlay, Snap, Widgets.
//! - `aetherwidgets.exe` has only the widgets' calls and its own small pill renderer -> LTO strips Taskbar,
//!   Start, QS, Overlay, Snap, Notch, Notification Worker, Media Worker.
//!
//! Strictly ZERO static imports of full-shell modules (`features`, `shell`).

use std::sync::atomic::{AtomicPtr, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    HMENU, IsIconic, PostMessageW, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
};
use windows::core::PCWSTR;
use crate::reg;
use crate::ids::{T_CLOCK, WM_W12_VOLKEY};
use crate::prefs::{FILES_OWN, SMALL};
use crate::session::{DIR, SHELL_MODE};
use crate::volume::{EP_VOL, MUTE};
use crate::wide::{pcw, to_wide_z};
use crate::win::{MSG, s, set_timer};

// ---------------------------------------------------------------------------
// Lean standalone-safe Win32 helpers (zero dependency on the shell)
// ---------------------------------------------------------------------------

/// True when Do Not Disturb is active (`HKCU\Software\AetherRS\DoNotDisturb != 0`).
#[inline]
pub fn dnd_is_on() -> bool {
    reg::get_dword(r"Software\AetherRS", "DoNotDisturb").unwrap_or(0) != 0
}

/// Height of the slim upper bar in "Top bar and dock" mode.
#[inline]
pub fn slim_h() -> i32 {
    s(if SMALL.get() { 32.0 } else { 38.0 } * (crate::prefs::TOP_SIZE.get() as f32 / 100.0)).max(s(32.0))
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
    if crate::prefs::look_on(crate::bar_fields::Look::ClockSec) && !super::away::now() {
        let wait = (1000 - st.wMilliseconds as i32 + 25).max(50) as u32;
        set_timer(T_CLOCK, wait);
    } else {
        let ms = st.wSecond as i32 * 1000 + st.wMilliseconds as i32;
        set_timer(T_CLOCK, (60000 - ms + 30).max(50) as u32);
    }
}

/// For the message window, before its own handling: stops what is only for the eye while nobody can see it, and starts it
/// again. Gives the new answer of `away::now` when it changed.
pub fn on_away(m: u32, wp: WPARAM, lp: LPARAM) -> Option<bool> {
    let away = super::away::on_message(m, wp, lp)?;
    widgets_visibility();
    notch_bars();
    if away {
        arm_clock();
    } else {
        // Its handler draws every clock and sets the next time itself.
        set_timer(T_CLOCK, 10);
    }
    Some(away)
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

/// Lightweight fallback `activate_window` used by standalone hosts (full shell overrides with `other_windows::activate_window`).
fn default_activate_window(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

// ---------------------------------------------------------------------------
// The table of calls between the parts
// ---------------------------------------------------------------------------

/// Everything this library asks of the program it runs in. Each program has one table that never changes, so a call
/// that somebody forgets to fill in does not compile. To add one: a field here, its value in `NONE`, the function at
/// the end of this file, and the entry in `SHELL_CALLS` (`shell/calls.rs`).
pub struct Table {
    pub shell: ShellCalls,
    pub taskbar: TaskbarHooks,
    pub notch: NotchCalls,
    pub widgets: WidgetCalls,
}

static NONE: Table =
    Table { shell: ShellCalls::NONE, taskbar: TaskbarHooks::NONE, notch: NotchCalls::NONE, widgets: WidgetCalls::NONE };

static TABLE: AtomicPtr<Table> = AtomicPtr::new(&raw const NONE as *mut Table);

/// Choose the table of this program. The first thing `main` does.
pub fn install(table: &'static Table) {
    TABLE.store(std::ptr::from_ref(table).cast_mut(), Ordering::Release);
}

#[inline]
fn table() -> &'static Table {
    // SAFETY: only `NONE` and the `&'static Table` of `install` are ever stored, and nothing writes through the pointer.
    unsafe { &*TABLE.load(Ordering::Acquire) }
}

/// Taskbar progress paused flag (mirrors `compat::TBPF_PAUSED`).
pub const TBPF_PAUSED: u32 = 8;

/// True when `id` is a synthetic tray-balloon notification AUMID (`"tray-balloon:..."`).
#[inline]
pub fn is_balloon_aumid(id: &str) -> bool {
    id.starts_with("tray-balloon:")
}

/// What the taskbar, Start and the other parts of the full shell do. Only `aethershell.exe` has all of it.
pub struct ShellCalls {
    pub shell_open: fn(&str),
    pub activate_window: fn(HWND),
    pub relayout: fn(),
    pub create_pill: fn(i32) -> HWND,
    pub render_pill: fn(HWND, i32),
    pub reserved: fn() -> (i32, i32),
    pub reserved_sides: fn() -> (i32, i32),
    pub bar_h: fn() -> i32,
    pub mica_load: fn() -> bool,
    pub media_apply: fn(),
    pub panel_toggle: fn(i32, i32, i32),
    pub panel_close: fn(),
    pub hk_toast: fn(&str, u16),
    pub wallapps_live_here: fn() -> bool,
    pub action_run: fn(&str),
    pub app_menu: fn(HWND, POINT, i32),
    pub winx_menu: fn(Option<HWND>),
    pub rad_bt_get: fn() -> i32,
    pub rad_start: fn(i32, bool) -> bool,
    pub toggle_dark: fn(),
    pub bar_hide_get: fn() -> i32,
    pub bar_hide_set: fn(i32),
    pub kbd_shown: fn() -> bool,
    pub balloon_click: fn(&str) -> Option<bool>,
    pub printer_click: fn(&str) -> bool,
    pub button_hidden: fn(HWND) -> bool,
    pub all_progress: fn() -> Vec<(HWND, u32, f32)>,
    pub program_path: fn(u32) -> String,
    pub app_name_of: fn(u32) -> String,
    pub reload_icons: fn(),
    pub power_saver_set: fn(bool),
    pub wall_flags_set: fn(bool, bool),
    pub pack_icon: fn(&str, i32) -> Option<IWICBitmapSource>,
    pub pack_frame_fallback: fn(IWICBitmapSource, i32) -> IWICBitmapSource,
    pub desk_menu_close: fn(),
    pub slideshow_current: fn() -> Option<String>,
    pub bat_hist_note: fn(i32, bool),
    pub invalidate_pills: fn(bool, bool),
    /// Which parts of the taskbar and widgets are shown right now, looked at again. `true` = also their place.
    pub apply_pills: fn(bool),
    /// Pins or running programs changed: Start makes its lists again when it opens. `true` = also the list of all programs.
    pub start_lists_changed: fn(bool),
    /// The windows of all programs are read again.
    pub refresh_windows: fn(),
    /// Explorer runs hidden beside the shell from now on (`true`), or has left.
    pub explorer_changed: fn(bool),
    pub main_menu: fn(HWND, POINT, bool),
    pub track_menu: fn(HMENU, HWND, POINT, bool) -> i32,
    pub bar_live: fn(crate::bar_plan::Part) -> bool,
}

impl ShellCalls {
    /// For a program without this part.
    pub const NONE: Self = Self {
        shell_open: default_shell_open,
        activate_window: default_activate_window,
        relayout: || {},
        create_pill: |_| HWND(std::ptr::null_mut()),
        render_pill: |_, _| {},
        reserved: || (0, 0),
        reserved_sides: || (0, 0),
        bar_h: || 0,
        mica_load: || false,
        media_apply: || {},
        panel_toggle: |_, _, _| {},
        panel_close: || {},
        hk_toast: |_, _| {},
        wallapps_live_here: || false,
        action_run: |_| {},
        app_menu: |_, _, _| {},
        winx_menu: |_| {},
        rad_bt_get: || -1,
        rad_start: |_, _| false,
        toggle_dark: || {},
        bar_hide_get: || 0,
        bar_hide_set: |_| {},
        kbd_shown: || false,
        balloon_click: |_| None,
        printer_click: |_| false,
        button_hidden: |_| false,
        all_progress: || Vec::new(),
        program_path: |_| String::new(),
        app_name_of: |_| String::new(),
        reload_icons: || {},
        power_saver_set: |_| {},
        wall_flags_set: |_, _| {},
        pack_icon: |_, _| None,
        pack_frame_fallback: |picture, _| picture,
        desk_menu_close: || {},
        slideshow_current: || None,
        bat_hist_note: |_, _| {},
        invalidate_pills: standalone_invalidate_widget_pills,
        apply_pills: |_| {},
        refresh_windows: || {},
        explorer_changed: |_| {},
        start_lists_changed: |_| {},
        main_menu: |_, _, _| {},
        track_menu: standalone_track_menu,
        bar_live: |_| false,
    };
}

/// What the notch does. `notch::NOTCH_CALLS` in `aethershell.exe` and `aetherisland.exe`.
pub struct NotchCalls {
    pub notch_pages_load: fn(),
    pub notch_media: fn(),
    pub notch_invalidate: fn(),
    pub notch_battery_alert: fn(i32) -> bool,
    pub notch_plug: fn(bool, i32),
    pub notch_enter_edit: fn(),
    pub notch_open_notifications: fn(),
    /// Starts or stops the moving bars and lyrics of the music.
    pub notch_bars: fn(),
    pub focus_view: fn() -> (i32, i32, i32),
    pub focus_phase: fn() -> crate::focus::Phase,
    pub focus_toggle: fn(),
    pub focus_reset: fn(),
    pub focus_end_if_due: fn(),
}

impl NotchCalls {
    /// For a program without this part.
    pub const NONE: Self = Self {
        notch_pages_load: || {},
        notch_media: || {},
        notch_invalidate: || {},
        notch_battery_alert: |_| false,
        notch_plug: |_, _| {},
        notch_enter_edit: || {},
        notch_open_notifications: || {},
        notch_bars: || {},
        focus_view: || (0, 0, 0),
        focus_phase: || crate::focus::Phase::Work,
        focus_toggle: || {},
        focus_reset: || {},
        focus_end_if_due: || {},
    };
}

/// What the desktop widgets do. `widgets::WIDGET_CALLS` in `aethershell.exe` and `aetherwidgets.exe`.
pub struct WidgetCalls {
    pub widgets_on_second: fn(),
    pub widgets_second_timer: fn(),
    pub widgets_stage_watch: fn(u32, LPARAM),
    pub widget_temp: fn() -> f32,
    pub widgets_visibility: fn(),
}

impl WidgetCalls {
    /// For a program without this part.
    pub const NONE: Self = Self {
        widgets_on_second: || {},
        widgets_second_timer: || {},
        widgets_stage_watch: |_, _| {},
        widget_temp: || -1.0,
        widgets_visibility: || {},
    };
}

/// Full-shell Taskbar layout/drawing callbacks used by `widgets/bar.rs` & `widgets/bar_edit.rs`.
/// Standalone `aetherwidgets.exe` keeps the no-op default so it never links the dock.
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
    pub bar_rect: fn(i32, &crate::bar::Pill) -> windows::Win32::Foundation::RECT,
    /// Draws one part by itself, as it looks on the taskbar: (part, x, width, height).
    pub draw_part: fn(crate::bar_plan::Part, f32, f32, f32),
}

impl TaskbarHooks {
    /// For a program without a taskbar.
    pub const NONE: Self = Self {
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
}

fn standalone_invalidate_widget_pills(_bottom: bool, top: bool) {
    if !top {
        return;
    }
    let pills = crate::bar::PILLS.borrow();
    for pi in (crate::bar::P_SYS as usize)..pills.len() {
        let h = pills[pi].h;
        if !h.0.is_null() {
            crate::win::w12_invalidate(h, None, false);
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

#[inline] pub fn shell_open(target: &str) { (table().shell.shell_open)(target); }
#[inline] pub fn activate_window(h: HWND) { (table().shell.activate_window)(h); }
#[inline] pub fn relayout() { (table().shell.relayout)(); }
#[inline] pub fn create_pill(pi: i32) -> HWND { (table().shell.create_pill)(pi) }
#[inline] pub fn render_pill(h: HWND, pi: i32) { (table().shell.render_pill)(h, pi); }
#[inline] pub fn reserved() -> (i32, i32) { (table().shell.reserved)() }
#[inline] pub fn reserved_sides() -> (i32, i32) { (table().shell.reserved_sides)() }
#[inline] pub fn bar_h() -> i32 { (table().shell.bar_h)() }
#[inline] pub fn mica_load() -> bool { (table().shell.mica_load)() }
#[inline] pub fn media_apply() { (table().shell.media_apply)(); }
#[inline] pub fn panel_close() { (table().shell.panel_close)(); }
#[inline] pub fn panel_toggle(kind: i32, x: i32, y: i32) { (table().shell.panel_toggle)(kind, x, y); }
#[inline] pub fn hk_toast(msg: &str, glyph: u16) { (table().shell.hk_toast)(msg, glyph); }
#[inline] pub fn wallapps_live_here() -> bool { (table().shell.wallapps_live_here)() }
#[inline] pub fn action_run(cmd: &str) { (table().shell.action_run)(cmd); }
#[inline] pub fn app_menu(h: HWND, pt: POINT, idx: i32) { (table().shell.app_menu)(h, pt, idx); }
#[inline] pub fn winx_menu(owner: Option<HWND>) { (table().shell.winx_menu)(owner); }
#[inline] pub fn rad_bt_get() -> i32 { (table().shell.rad_bt_get)() }
#[inline] pub fn rad_start(kind: i32, on: bool) -> bool { (table().shell.rad_start)(kind, on) }
#[inline] pub fn toggle_dark() { (table().shell.toggle_dark)(); }
#[inline] pub fn bar_hide_get() -> i32 { (table().shell.bar_hide_get)() }
#[inline] pub fn bar_hide_set(v: i32) { (table().shell.bar_hide_set)(v); }
#[inline] pub fn kbd_shown() -> bool { (table().shell.kbd_shown)() }
#[inline] pub fn balloon_click(aumid: &str) -> Option<bool> { (table().shell.balloon_click)(aumid) }
#[inline] pub fn printer_click(aumid: &str) -> bool { (table().shell.printer_click)(aumid) }

#[inline] pub fn notch_pages_load() { (table().notch.notch_pages_load)(); }
#[inline] pub fn notch_media() { (table().notch.notch_media)(); }
#[inline] pub fn notch_invalidate() { (table().notch.notch_invalidate)(); }
#[inline] pub fn notch_battery_alert(lvl: i32) -> bool { (table().notch.notch_battery_alert)(lvl) }
#[inline] pub fn notch_plug(ch: bool, lvl: i32) { (table().notch.notch_plug)(ch, lvl); }
#[inline] pub fn notch_enter_edit() { (table().notch.notch_enter_edit)(); }
#[inline] pub fn notch_open_notifications() { (table().notch.notch_open_notifications)(); }
#[inline] pub fn notch_bars() { (table().notch.notch_bars)(); }
#[inline] pub fn focus_view() -> (i32, i32, i32) { (table().notch.focus_view)() }
#[inline] pub fn focus_phase() -> crate::focus::Phase { (table().notch.focus_phase)() }
#[inline] pub fn focus_toggle() { (table().notch.focus_toggle)(); }
#[inline] pub fn focus_reset() { (table().notch.focus_reset)(); }
#[inline] pub fn focus_end_if_due() { (table().notch.focus_end_if_due)(); }

#[inline] pub fn widgets_on_second() { (table().widgets.widgets_on_second)(); }
#[inline] pub fn widgets_second_timer() { (table().widgets.widgets_second_timer)(); }
#[inline] pub fn widgets_stage_watch(m: u32, lp: LPARAM) { (table().widgets.widgets_stage_watch)(m, lp); }
#[inline] pub fn widget_temp() -> f32 { (table().widgets.widget_temp)() }
#[inline] pub fn widgets_visibility() { (table().widgets.widgets_visibility)(); }
#[inline] pub fn bat_hist_note(pct: i32, charging: bool) { (table().shell.bat_hist_note)(pct, charging); }
#[inline] pub fn apply_pills(place: bool) { (table().shell.apply_pills)(place); }
#[inline] pub fn start_lists_changed(all: bool) { (table().shell.start_lists_changed)(all); }
#[inline] pub fn refresh_windows() { (table().shell.refresh_windows)(); }
#[inline] pub fn explorer_changed(up: bool) { (table().shell.explorer_changed)(up); }
#[inline] pub fn invalidate_pills(bottom: bool, top: bool) { (table().shell.invalidate_pills)(bottom, top); }
#[inline] pub fn main_menu(owner: HWND, pt: POINT, from_top: bool) { (table().shell.main_menu)(owner, pt, from_top); }
#[inline] pub fn track_menu(m: HMENU, owner: HWND, pt: POINT, from_top: bool) -> i32 { (table().shell.track_menu)(m, owner, pt, from_top) }
#[inline] pub fn bar_live(p: crate::bar_plan::Part) -> bool { (table().shell.bar_live)(p) }
#[inline] pub fn tb() -> &'static TaskbarHooks { &table().taskbar }
#[inline] pub fn button_hidden(h: HWND) -> bool { (table().shell.button_hidden)(h) }
#[inline] pub fn all_progress() -> Vec<(HWND, u32, f32)> { (table().shell.all_progress)() }
#[inline] pub fn program_path(pid: u32) -> String { (table().shell.program_path)(pid) }
#[inline] pub fn app_name_of(pid: u32) -> String { (table().shell.app_name_of)(pid) }
#[inline] pub fn reload_icons() { (table().shell.reload_icons)(); }
#[inline] pub fn power_saver_set(on: bool) { (table().shell.power_saver_set)(on); }
#[inline] pub fn wall_flags_set(sync: bool, apps: bool) { (table().shell.wall_flags_set)(sync, apps); }
#[inline] pub fn pack_icon(name: &str, size: i32) -> Option<IWICBitmapSource> { (table().shell.pack_icon)(name, size) }
#[inline] pub fn pack_frame_fallback(s: IWICBitmapSource, size: i32) -> IWICBitmapSource { (table().shell.pack_frame_fallback)(s, size) }
#[inline] pub fn desk_menu_close() { (table().shell.desk_menu_close)(); }
#[inline] pub fn slideshow_current() -> Option<String> { (table().shell.slideshow_current)() }
