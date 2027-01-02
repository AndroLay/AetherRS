//! The window in front: whether it fills the screen, and what the taskbar, the notch and game mode do about it.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use aether_shell_rt::bar::POP_OPEN;
use aether_shell_rt::drawing::release_mem;
use aether_shell_rt::ids::{T_QUIET, T_REFRESH};
use aether_shell_rt::prefs::DESK_LAYER;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, FG_RECT, FG_VALID, FULLSCREEN, GAME_FS, GAME_HOOK, QUIET, SHELL_MODE};
use aether_shell_rt::win::{kill_timer, set_timer};
use aether_shell_rt::window_identity::{is_desktop_skin, is_our_window, window_class};
use crate::features::windows_compat;

/// The class of a system popup (Start, Search, Quick Settings, Task View). The top pills are hidden while one is
/// open.
pub(crate) fn is_system_flyout(cls: &str) -> bool {
    matches!(
        cls,
        "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "#32768"
            | "tooltips_class32"
            | "ControlCenterWindow" // Quick Settings (Win+A) from the dock: the clock pill must not change
    )
}

/// Updates the focus, full-screen and flyout states, then the pills. Called from the WinEvent hook and the timer
/// `T_REFRESH`.
/// Snapshot of the last stable foreground window + fullscreen state seen by `T_FGPOLL` / `update_foreground`
/// so idle ticks skip redundant `window_class` allocations, DWM queries, and `apply_pills(false)` calls,
/// while NEVER going stale after a fullscreen enter/exit transition.
static LAST_FGPOLL_STATE: SyncCell<Cell<(isize, i32, i32, i32, i32, bool)>> =
    SyncCell::new(Cell::new((0, 0, 0, 0, 0, false)));

/// Fast-path foreground check for `T_FGPOLL` (fallback alongside `SetWinEventHook`).
pub fn update_foreground_poll() {
    // SAFETY: only reads window state and moves stuck system dialogs when due.
    unsafe { crate::shell::stuck_dialogs::sweep_dialogs_if_due() };
    let fg = unsafe { GetForegroundWindow() };
    if !POP_OPEN.get()
        && !QUIET.get()
        && !fg.0.is_null()
        && fg == LAST_APP.get()
        && unsafe { IsWindowVisible(fg) }.as_bool()
        && !unsafe { IsIconic(fg) }.as_bool()
    {
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(fg, &mut wr) }.is_ok() {
            let cur = (fg.0 as isize, wr.left, wr.top, wr.right, wr.bottom, FULLSCREEN.get());
            if cur == LAST_FGPOLL_STATE.get() {
                return;
            }
            LAST_FGPOLL_STATE.set(cur);
        }
    } else {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    update_foreground(false);
}

pub fn update_foreground(force: bool) {
    look_at_front(force);
    super::widgets::widgets_cover();
}

fn look_at_front(force: bool) {
    if force {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    // SAFETY: GetForegroundWindow has no parameters.
    let fg = unsafe { GetForegroundWindow() };
    let has_fg = !fg.0.is_null();
    if has_fg {
        unsafe { crate::shell::stuck_dialogs::center_stuck_system_dialog(fg) };
        // Auto-pause Night Light for color-critical design/print apps only when foreground HWND changes.
        static LAST_NL_FG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
        let cur = fg.0 as isize;
        if LAST_NL_FG.swap(cur, std::sync::atomic::Ordering::Relaxed) != cur {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
            let exe = if pid != 0 {
                let p = windows_compat::taskbar_api::program_path(pid);
                p.rsplit('\\').next().unwrap_or(&p).to_string()
            } else {
                String::new()
            };
            crate::shell::nightlight::on_foreground_exe(&exe);
        }
    }
    // SAFETY: only reads window state and moves stuck system dialogs.
    unsafe { crate::shell::stuck_dialogs::sweep_dialogs_if_due() };
    if has_fg && is_our_window(fg) {
        crate::features::dock::hide::think(); // the last program may have been minimized or closed
        // a dock flyout set POP_OPEN; the system popup is closed already
        if POP_OPEN.get() {
            POP_OPEN.set(false);
            crate::features::dock::pills::apply_pills(false);
        }
        return;
    }
    let cls: String = if has_fg { window_class(fg) } else { String::new() };
    // The desktop is active (a click on it, Win+D, or a window of Wallpaper Engine/Lively): keep the widgets right
    // above the desktop.
    let wall_app = has_fg && crate::features::wallpaper::windows::is_wallpaper_app_window(fg);
    let desk_cls = cls == "Progman" || cls == "WorkerW" || cls == crate::features::desktop::window::DESK_INTERIM_CLASS_NAME || wall_app || is_desktop_skin(&cls);
    if DESK_LAYER.get() && ((has_fg && desk_cls) || (!has_fg && crate::features::wallpaper::windows::wallapps_active())) {
        // Our own desktop window when there is one: while the UWP host runs, Explorer's desktop (which can
        // also get focus) lies below it, and widgets stacked on Explorer's would end up hidden.
        let d = DESK.get();
        crate::features::wallpaper::pills::pills_to_desk(Some(if d.0.is_null() { fg } else { d }));
    }
    if has_fg && is_system_flyout(&cls) {
        // Start, Search, Quick Settings, Task View: the top pills are hidden while they are open.
        if !POP_OPEN.get() {
            POP_OPEN.set(true);
            crate::features::dock::pills::apply_pills(false);
        }
        return;
    }
    let mut valid = false;
    // `fs`: on the screen with the taskbar; `any_fs`: on any screen (the keyboard hook steps aside for games).
    let (mut any_fs, mut fs) = (false, false);
    let mut fr = RECT::default();
    let mut raw_wr = RECT::default();
    if has_fg
        && unsafe { IsWindowVisible(fg) }.as_bool()
        && !unsafe { IsIconic(fg) }.as_bool()
        && !desk_cls
        && cls != "Shell_TrayWnd"
        && cls != "Shell_SecondaryTrayWnd"
    {
        // SAFETY: fr is a RECT that lives during the call; its size is the struct's.
        let dwm_ok = unsafe {
            DwmGetWindowAttribute(
                fg,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut fr as *mut RECT as *mut c_void,
                size_of::<RECT>() as u32,
            )
        }
        .is_ok();
        if !dwm_ok {
            let _ = unsafe { GetWindowRect(fg, &mut fr) };
        }
        valid = true;
        let mut wr = RECT::default();
        let _ = unsafe { GetWindowRect(fg, &mut wr) };
        raw_wr = wr;
        // The frame of a maximized window reaches past the space it fills. When the taskbar hides itself, it would reach
        // past the screen and look like full screen.
        if crate::features::dock::hide::on() && unsafe { IsZoomed(fg) }.as_bool() {
            wr = fr;
        }
        // SAFETY: mi.cbSize is set before GetMonitorInfoW.
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY) };
        if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
            let style = unsafe { GetWindowLongW(fg, GWL_STYLE) } as u32;
            let zoomed = unsafe { IsZoomed(fg) }.as_bool();
            let frame = if dwm_ok { fr } else { wr };
            let target = crate::shell::monitors::target_monitor().monitor;
            any_fs = crate::features::dock::fit::is_fullscreen_window(style, zoomed, frame, mi.rcMonitor);
            fs = any_fs && mi.rcMonitor == target;
        }
    }
    if valid {
        LAST_APP.set(fg);
    } else {
        // Win+D, Win+M or minimize: the last program is minimized and the desktop is active. The desktop was opened
        // on purpose, so the quiet time ends and the widgets appear at once. When a program closes, its window is
        // gone (IsWindow fails), so the quiet time keeps holding the pills back.
        let la = LAST_APP.get();
        let la_minimized = !la.0.is_null()
            && unsafe { IsWindow(Some(la)) }.as_bool()
            && unsafe { IsIconic(la) }.as_bool();
        if QUIET.get() && FG_VALID.get() && has_fg && desk_cls && la_minimized {
            QUIET.set(false);
            kill_timer(T_QUIET);
        }
    }
    // Quiet time: passing states (desktop, taskbar, no focus) are not noted.
    if QUIET.get() && !valid {
        return;
    }
    let pop_was = POP_OPEN.get();
    POP_OPEN.set(false);
    let old_rect = FG_RECT.get();
    // SAFETY: both RECTs live during the call.
    let same_rect = unsafe { EqualRect(&fr, &old_rect) }.as_bool();
    // The kind of full screen, for the notch: video (browser/player) or game (anything else).
    let kind = if fs { fs_kind(fg) } else { 0 };
    let kind_same = kind == aether_shell_rt::session::FS_KIND.get();
    aether_shell_rt::session::FS_KIND.set(kind);
    if !force && !pop_was && kind_same && valid == FG_VALID.get() && fs == FULLSCREEN.get() && (!valid || same_rect) {
        crate::features::dock::pills::apply_pills(false); // the focus is the same, but a dock flyout may just have closed
        return;
    }
    FG_VALID.set(valid);
    FG_RECT.set(fr);
    FULLSCREEN.set(fs);
    if valid {
        LAST_FGPOLL_STATE.set((fg.0 as isize, raw_wr.left, raw_wr.top, raw_wr.right, raw_wr.bottom, fs));
    } else {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    crate::features::game::look();
    // Game mode: the keyboard hook reads GAME_FS. With gamehook=0 (outside shell mode) the hook is removed during
    // full screen.
    let game_was = GAME_FS.swap(any_fs, std::sync::atomic::Ordering::Relaxed);
    if game_was != any_fs && !GAME_HOOK.get() && !SHELL_MODE.get() {
        if any_fs {
            crate::shell::keyboard_hook::kb_hook_stop();
            log("game mode: full screen, keyboard hook removed (gamehook=0)");
        } else {
            crate::shell::keyboard_hook::kb_hook_start();
            log("game mode: full screen ended, keyboard hook active again");
        }
    }
    if fs {
        // The dock isn't visible during full screen: free the buffer and give back memory.
        release_mem();
        // Heaps only: pushing the pages out (`SetProcessWorkingSetSize`) makes Windows compress and read them back.
        crate::log::trim_heaps();
    }
    crate::features::dock::pills::apply_pills(false);
}

/// Processes whose full screen counts as video. `[shell] notchvideoapps` adds exe names (separated by commas, without
/// ".exe"). Every other full screen counts as a game.
const FS_VIDEO_EXES: &[&str] = &[
    "zen", "firefox", "chrome", "msedge", "brave", "opera", "opera_gx", "vivaldi", "librewolf", "floorp",
    "waterfox", "thorium", "chromium", "arc", "vlc", "mpv", "mpc-hc", "mpc-hc64", "mpc-be", "mpc-be64",
    "potplayer", "potplayermini", "potplayermini64", "wmplayer", "applicationframehost", "microsoft.media.player",
    "kodi", "plex", "stremio", "spotify", "netflix", "smplayer", "mpvnet", "celluloid", "obs64",
];

/// The last window whose kind was worked out: T_FGPOLL (2 s) doesn't open the process again and again during full
/// screen.
static FS_KIND_CACHE: SyncCell<Cell<(isize, u8)>> = SyncCell::new(Cell::new((0, 0)));

/// 1 = video, 2 = game.
fn fs_kind(h: HWND) -> u8 {
    let (ch, ck) = FS_KIND_CACHE.get();
    if ch == h.0 as isize && ck != 0 {
        return ck;
    }
    let k = fs_kind_uncached(h);
    FS_KIND_CACHE.set((h.0 as isize, k));
    k
}

fn fs_kind_uncached(h: HWND) -> u8 {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let mut pid = 0u32;
    // SAFETY: pid is local; h comes from GetForegroundWindow.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    if pid == 0 {
        return 2;
    }
    let mut name = String::new();
    // SAFETY: the process handle is closed before leaving; the buffer is local.
    unsafe {
        if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 260];
            let mut n = buf.len() as u32;
            if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n)
                .is_ok()
            {
                name = String::from_utf16_lossy(&buf[..n as usize]);
            }
            let _ = windows::Win32::Foundation::CloseHandle(hp);
        }
    }
    let base = name.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base).to_string();
    if base.is_empty() {
        return 2;
    }
    if FS_VIDEO_EXES.contains(&base.as_str()) {
        return 1;
    }
    let extra = aether_shell_rt::prefs::ini_string("shell", "notchvideoapps", "", 512).to_ascii_lowercase();
    if extra.split(',').map(|s| s.trim().trim_end_matches(".exe")).any(|s| !s.is_empty() && s == base) {
        return 1;
    }
    2
}

/// Plans an update of the focus state in 60 ms (timer `T_REFRESH`).
pub fn schedule_refresh() {
    set_timer(T_REFRESH, 60);
}

/// The program window that was active last.
static LAST_APP: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
