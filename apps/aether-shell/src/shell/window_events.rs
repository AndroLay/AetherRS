//! What Windows says about the windows of other programs (WinEvent hooks): opened, closed, moved, in front.

use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use aether_shell_rt::bar::{MAXPILLS, PILLS, P_TOP, pills_ensure};
use aether_shell_rt::prefs::{DESK_LAYER, FILES_OWN, ini_int};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::{FULLSCREEN, QUITTING, SHELL_MODE, TRAY_WND};
use aether_shell_rt::win::{kill_timer, set_timer};
use aether_shell_rt::window_identity::{is_our_window, is_task_window};

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// `EVENT_OBJECT_UNCLOAKED` (0x8018) isn't exported by windows 0.61.3.
const EV_OBJECT_UNCLOAKED: u32 = 0x8018;

/// The hooks of [`start`], for [`stop`].
static HOOKS: SyncCell<Cell<[HWINEVENTHOOK; 5]>> = SyncCell::new(Cell::new([HWINEVENTHOOK(std::ptr::null_mut()); 5]));

/// Listen to the windows of all other programs (not to our own).
pub(crate) fn start() {
    let hook = |first: u32, last: u32| {
        // SAFETY: the function lives as long as the program.
        unsafe { SetWinEventHook(first, last, None, Some(win_event_proc), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
    };
    HOOKS.set([
        hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        hook(0x8017, EV_OBJECT_UNCLOAKED), // from EVENT_OBJECT_CLOAKED
        hook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
        hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW),
    ]);
}

/// At the end of the shell.
pub(crate) fn stop() {
    watch_place(HWND(std::ptr::null_mut()));
    for h in HOOKS.replace([HWINEVENTHOOK(std::ptr::null_mut()); 5]) {
        if !h.0.is_null() {
            // SAFETY: our own hook, removed once.
            let _ = unsafe { UnhookWinEvent(h) };
        }
    }
}

/// Is `h` known as a window of one of the programs in `APPS`?
fn is_known_app_window(h: HWND) -> bool {
    let apps = APPS.borrow();
    apps.iter().any(|a| a.wins.contains(&h))
}

/// a visible top-level window that counts as a new program. Title and cloaking are left out on purpose: at this
/// moment they are often not set yet.
fn is_new_app_window(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || is_our_window(h) {
            return false;
        }
        if GetAncestor(h, GA_ROOT) != h {
            return false;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_APPWINDOW.0) == 0 {
            if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
                return false;
            }
            if let Ok(owner) = GetWindow(h, GW_OWNER) {
                if !owner.0.is_null() {
                    return false;
                }
            }
        }
    }
    let cls = crate::shell::other_windows::class_of(h);
    if crate::shell::foreground::is_system_flyout(&cls) {
        return false;
    }
    !matches!(cls.as_str(), "Progman" | "AetherRSDesktop" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// hides the top pills when a new program window appears, then a quiet time of 2.5 s.
fn pills_hide_for() {
    if DESK_LAYER.get() {
        return; // desktop layer: the new window opens above the widgets
    }
    pills_ensure();
    // Collect the handles first, so that PILLS isn't borrowed during ShowWindow.
    let mut hide: Vec<HWND> = Vec::new();
    {
        let mut pills = PILLS.borrow_mut();
        for i in (P_TOP as usize)..(MAXPILLS as usize) {
            let p = &mut pills[i];
            if p.h.0.is_null() || !p.shown {
                continue;
            }
            hide.push(p.h);
            p.shown = false;
        }
    }
    for h in hide {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    crate::features::dock::clicks::quiet_start(2500);
}

/// A Windows File Explorer window another program asked for, while AetherRS File Explorer replaces it. Windows a
/// bare Explorer restores on its own while the UWP host starts or stops one are not requests.
fn folder_window_wanted(h: HWND) -> bool {
    if !FILES_OWN.get() || ini_int("files", "catch", 1) == 0 || !aether_shell_core::programs::apps::files_replace_mode() {
        return false;
    }
    if !crate::features::windows_compat::store_host::explorer_in_transit() {
        return true;
    }
    let mut pid = 0u32;
    // SAFETY: pid is an output; the command line reader closes its handles.
    let cmd = unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        process_cmdline(pid)
    };
    cmd.is_some_and(|c| aether_shell_core::takeover::explorer_takeover::has_arguments(&c))
}

/// The hook on the window in front, and the thread it listens to.
static PLACE_HOOK: SyncCell<Cell<(HWINEVENTHOOK, u32)>> = SyncCell::new(Cell::new((HWINEVENTHOOK(std::ptr::null_mut()), 0)));

/// Hear when the window in front moves, changes its size, or fills the screen (F11). Only its own thread is listened to:
/// for all programs together these events come with every movement of the mouse.
pub(crate) fn watch_place(h: HWND) {
    let mut pid = 0u32;
    // SAFETY: a plain question.
    let tid = unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let (old, was) = PLACE_HOOK.get();
    if tid == was {
        return;
    }
    if !old.0.is_null() {
        // SAFETY: our own hook, removed once.
        let _ = unsafe { UnhookWinEvent(old) };
    }
    let mut new = HWINEVENTHOOK(std::ptr::null_mut());
    if tid != 0 && pid != std::process::id() {
        // SAFETY: the function lives as long as the program; 2 = not for our own windows.
        new = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(win_event_proc), pid, tid, 2) };
    }
    PLACE_HOOK.set((new, tid));
}

/// Look at the window in front across a short self-terminating settle burst (60 ms -> 220 ms -> 480 ms).
/// Instant transitions (Chromium, games, Media Player) react on beat 1 (60 ms); animated fullscreen fades
/// (Firefox / Zen Browser `full-screen-api.transition-duration` ~200-400 ms) are caught on beat 2/3, then
/// the timer stops completely (0% idle CPU).
pub(crate) fn look_soon() {
    LOOK_STAGE.set(1);
    set_timer(aether_shell_rt::ids::T_LOOK, 60);
}

static LOOK_STAGE: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

/// `T_LOOK`.
pub(crate) fn look_now() {
    let stage = LOOK_STAGE.get();
    kill_timer(aether_shell_rt::ids::T_LOOK);
    let fs_before = FULLSCREEN.get();
    crate::shell::foreground::update_foreground(false);
    let fs_after = FULLSCREEN.get();
    if stage == 1 && fs_before == fs_after {
        LOOK_STAGE.set(2);
        set_timer(aether_shell_rt::ids::T_LOOK, 180); // ~240 ms total (after Gecko 200 ms fade)
    } else if stage == 2 && fs_before == fs_after {
        LOOK_STAGE.set(3);
        set_timer(aether_shell_rt::ids::T_LOOK, 240); // ~480 ms total (slow fade / transition window close)
    } else {
        LOOK_STAGE.set(0);
    }
}

fn same_process_as_fg(h: HWND, fg: HWND) -> bool {
    if h.0.is_null() || fg.0.is_null() {
        return false;
    }
    if h == fg {
        return true;
    }
    let (mut p1, mut p2) = (0u32, 0u32);
    // SAFETY: plain thread/pid queries.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut p1));
        GetWindowThreadProcessId(fg, Some(&mut p2));
    }
    p1 != 0 && p1 == p2
}

/// WinEvent hook for program windows, the Windows taskbar and the foreground.
pub unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    ev: u32,
    h: HWND,
    obj: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if QUITTING.get() {
        return;
    }
    let has_h = !h.0.is_null();
    let is_self = (child as u32) == CHILDID_SELF;
    let is_win = obj == OBJID_WINDOW.0;
    if ev == EVENT_SYSTEM_MINIMIZESTART && is_win && has_h {
        crate::features::dock::minimize::min_anim_start(h);
        crate::features::desktop::minimized::hide_minimized_stub(h);
        crate::features::snap::tiling::tile_soon();
    }
    if ev == EVENT_OBJECT_SHOW {
        // Explorer shows its taskbar again: hide it.
        if has_h && is_win {
            if IsIconic(h).as_bool() {
                crate::features::desktop::minimized::hide_minimized_stub(h);
            }
            let cls = crate::shell::other_windows::class_of(h);
            if h == TRAY_WND.get()
                || h == crate::features::explorer_bar::tray_wnd()
                || cls == "Shell_TrayWnd"
                || cls == "Shell_SecondaryTrayWnd"
            {
                crate::features::explorer_bar::disable_async(h);
                let _ = ShowWindowAsync(h, SW_HIDE);
                return;
            }
        }
        if has_h && is_win && is_self && crate::shell::other_windows::class_of(h) == "CabinetWClass" && folder_window_wanted(h) {
            aether_shell_core::takeover::explorer_takeover::watch(h);
            return;
        }
        if has_h && is_win && is_self {
            crate::shell::stuck_dialogs::center_stuck_system_dialog(h);
            if is_new_app_window(h) {
                pills_hide_for();
                crate::features::snap::rules::window_shown(h);
            }
            // Browsers like Firefox/Zen show a transient fade overlay window on fullscreen enter/exit.
            let fg = GetForegroundWindow();
            if same_process_as_fg(h, fg) {
                look_soon();
            }
        }
        return;
    }
    if ev == EVENT_OBJECT_DESTROY {
        if has_h && is_win {
            crate::shell::stuck_dialogs::forget(h);
        }
        // A program window closed: the focus passes over the desktop without showing the top pills, and its partners
        // in a snap group stay visible (not covered by a window behind).
        if has_h && is_win && is_self && is_known_app_window(h) {
            crate::features::snap::groups::snap_on_window_closed(h);
            crate::features::snap::rules::window_gone(h);
            crate::features::dock::clicks::quiet_start(1000);
            crate::shell::foreground::schedule_refresh();
        }
        if has_h && is_win && is_self {
            let fg = GetForegroundWindow();
            if same_process_as_fg(h, fg) {
                look_soon();
            }
        }
        return;
    }
    if ev == EVENT_OBJECT_LOCATIONCHANGE {
        if is_win && is_self && has_h {
            crate::features::snap::linked::follow(h);
            let fg = GetForegroundWindow();
            if h == fg {
                if crate::features::snap::tiling::tiling_on() && crate::features::snap::tiling::restored(h) {
                    crate::features::snap::tiling::tile_soon();
                }
                look_soon();
            } else if same_process_as_fg(h, fg) {
                look_soon();
            }
        }
        return;
    }
    if ev == 0x000A /* EVENT_SYSTEM_MOVESIZESTART */ {
        if is_win && has_h {
            let sizing = SHELL_MODE.get() && crate::features::snap::linked::start(h);
            let arranged = crate::features::snap::tiling::tiling_on() && crate::features::snap::tiling::drag_start(h);
            if !sizing && !arranged {
                crate::features::snap::drag::snap_drag_start(h);
            }
        }
        return;
    }
    if ev == EVENT_SYSTEM_MOVESIZEEND {
        if is_win && has_h {
            // After a pull the others are still on their way, so the groups are not checked then.
            if !crate::features::snap::linked::end(h) {
                crate::features::snap::drag::snap_drag_end(h);
                crate::features::snap::groups::look();
            }
            crate::features::snap::tiling::drag_end(h);
            crate::features::snap::tiling::tile_after(40);
        }
        crate::shell::foreground::update_foreground(false);
        return;
    }
    if ev == EVENT_SYSTEM_MINIMIZEEND && is_win && has_h {
        // Restored in any way: the note that it was maximized no longer counts.
        crate::shell::other_windows::take_dock_zoomed(h);
        crate::features::snap::tiling::tile_soon();
    }
    if ev == EVENT_SYSTEM_MINIMIZEEND && is_win && has_h && is_new_app_window(h) {
        pills_hide_for(); // the program was restored from the dock
    }
    if ev == EVENT_SYSTEM_FOREGROUND && is_win && has_h {
        // Uploads and Open: File Explorer stands in for the Windows dialog (Settings > File Explorer).
        if FILES_OWN.get() && ini_int("files", "picker", 1) != 0 {
            aether_shell_core::files::picker_watch::watch(h);
        }
        crate::shell::stuck_dialogs::center_stuck_system_dialog(h);
        crate::features::personal::dim::on_foreground(h);
        crate::features::snap::assist::front_is(h);
        crate::features::kbd::look();
        watch_place(h);
    }
    if ev == EVENT_SYSTEM_FOREGROUND || ev == EVENT_SYSTEM_MINIMIZESTART || ev == EVENT_SYSTEM_MINIMIZEEND {
        crate::shell::foreground::update_foreground(false);
        crate::shell::foreground::schedule_refresh();
        return;
    }
    if !is_win || !is_self || !has_h {
        return;
    }
    if ev == EV_OBJECT_UNCLOAKED {
        crate::shell::stuck_dialogs::center_stuck_system_dialog(h);
        // Uncloaked: only taskbar windows.
        if is_task_window(h) {
            crate::features::snap::tiling::tile_soon();
            crate::shell::foreground::schedule_refresh();
        }
        return;
    }
    // Cloaked: only windows we know.
    if is_known_app_window(h) {
        crate::shell::foreground::schedule_refresh();
    }
}
